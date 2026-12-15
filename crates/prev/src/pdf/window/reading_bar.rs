//! Mac PDF reading controls. All document actions go through the window's
//! existing messages. Only opening the existing native Share menu is new.
pub(super) mod arranging;
pub(crate) mod customize;
mod fullscreen;
mod name_popover;
use crate::ui::text_field as page_field;

use super::*;
use crate::ui::reading::controls::{self, Panel};
use crate::ui::reading::{self as bar, BarScale, Glyph, document as doc};
use customize::{Customize, Item, Layout, place_zones};
use iced::widget::{button, text as label};

const POPOVER_GAP: f32 = 6.; // standard gap below reading bar anchor (matches popover.rs)
/// Search's width with its ⌘F hint. Narrower, the hint is hidden.
const SEARCH_BASIS: f32 = 110.;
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

    /// Wish #188 & #211: a field holding a search keeps at least `min` room for
    /// the typed word (about twelve letters and the caret), a four-digit match
    /// count, and Clear (so narrow bars like 480 pt stay inline without dropping
    /// the count onto the tab row), and immediately expands up to `basis`/`cap`
    /// ahead of extra tools so the clickable Previous/Next arrows and magnifier
    /// stay visible whenever room exists.
    pub fn searching(scale: BarScale) -> Self {
        let parts = SearchRoom::new(scale);
        let status = SearchRoom::status_room();
        let min = parts.pad + parts.text + parts.clear + status;
        let full = min + 2. * parts.arrow + parts.icon;
        Self {
            min,
            basis: full,
            cap: full.max(SEARCH_CAP),
        }
    }
}

/// Wish #188 & #211: what a Search field holding a search is made of, in
/// points: its side padding and the spacing after the magnifier's place, then
/// each part with the five points of spacing before it. The typed text keeps
/// room for up to twelve letters and its caret. On the bar the match count
/// and clickable previous/next arrows come ahead of the decorative magnifier,
/// so the magnifier steps aside first when space is tight. In the narrow
/// bar's drop-down, the arrows stay beside the word while the count moves to
/// the row under the field if needed.
pub(super) struct SearchRoom {
    pad: f32,
    icon: f32,
    text: f32,
    arrow: f32,
    clear: f32,
}

/// The word a Search field keeps room for: twelve letters.
const SEARCH_WORD: &str = "glycogenesis";

impl SearchRoom {
    fn new(scale: BarScale) -> Self {
        Self {
            pad: 16. + 5.,
            icon: Glyph::Search.width_at(scale),
            text: measure(SEARCH_WORD, scale.points(11.5), crate::ui::font::TEXT).ceil() + 2.,
            arrow: scale.points(21.) + 5.,
            clear: scale.points(21.) + 5.,
        }
    }

    /// Room for a match count of up to "8888 of 8888" and its spacing.
    fn status_room() -> f32 {
        let line = crate::fl!("pdf-search-match", current = 8888, total = 8888);
        measure(&line, SEARCH_STATUS_SIZE, crate::ui::font::TEXT).ceil() + 5.
    }

    /// Which parts show beside the typed text in a field `width` wide,
    /// given the measured width of the typed query, whether it has arrows and
    /// Clear, how wide its match count is (zero for none), and whether the
    /// count must stay in the field.
    fn fit(
        &self,
        width: f32,
        query_width: f32,
        arrows: bool,
        clear: bool,
        status: f32,
        status_inside: bool,
    ) -> SearchParts {
        let clear = if clear { self.clear } else { 0. };
        let arrows_w = if arrows { 2. * self.arrow } else { 0. };
        let status_w = if status > 0. { status + 5. } else { 0. };
        // Keep room for the typed word (up to twelve letters), with at least
        // 36 pt even for a short query so typing further stays comfortable.
        let text_w = query_width.clamp(36.0_f32.min(self.text), self.text);
        let base = self.pad + text_w + clear;
        if status_inside {
            let show_status = status_w > 0. && width >= base + status_w;
            let with_status = base + if show_status { status_w } else { 0. };
            let show_arrows = arrows && width >= with_status + arrows_w;
            let with_arrows = with_status + if show_arrows { arrows_w } else { 0. };
            return SearchParts {
                icon: width >= with_arrows + self.icon,
                arrows: show_arrows,
                status: show_status,
            };
        }
        let show_arrows = arrows && width >= base + arrows_w;
        let with_arrows = base + if show_arrows { arrows_w } else { 0. };
        let show_status = status_w > 0. && width >= with_arrows + status_w;
        let with_status = with_arrows + if show_status { status_w } else { 0. };
        SearchParts {
            icon: width >= with_status + self.icon,
            arrows: show_arrows,
            status: show_status,
        }
    }
}

/// The parts [`SearchRoom::fit`] keeps beside the typed text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SearchParts {
    icon: bool,
    arrows: bool,
    status: bool,
}

/// The height of the row attached under a Search field whose status has
/// no room beside the typed word (see [`SearchRoom`]), and the status's
/// size. These are drawn points, the same at both bar scales.
pub(crate) const SEARCH_STATUS_ROW: f32 = 28.;
pub(crate) const SEARCH_STATUS_SIZE: f32 = 12.;

/// Where a narrow search field puts its status row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusAttach {
    /// Floating under the field in the bar, over the page, taking no clicks.
    Below,
    /// As the next row of the panel the field sits in.
    InPanel,
}
/// The right edge of the green window button in AppKit's unified toolbar:
/// origin 65, diameter 14.
const GREEN_BUTTON_EDGE: f32 = 79.;
const NAME_FIRST: f32 = 100.;
const NAME_CAP: f32 = 240.;
const WIDE_NAME_CAP: f32 = 520.;
/// Room between the name and the Search icon ink or pill.
const NAME_SPACE: f32 = 16.;
/// How far the name grows past its page line before the pill returns.
const NAME_RISE: f32 = 20.;
/// Tools kept ahead of the Search pill.
const KEPT: usize = 3;
/// Wish #187: the zoom pair appears only while each of the four equal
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
    Glyph::Sidebar,
    Glyph::Back,
    Glyph::Forward,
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

struct OrdinaryBar {
    leading: f32,
    trailing: f32,
    gap: f32,
    tail: f32,
    hidden: Vec<Item>,
    /// Wish #187: the space from the last left-hand tool to Zoom Out, when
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
    compact: bool,
}

/// Use the same fitted button slots for layout and hit testing. A new
/// group earns a place only if the name, search field and zoom pair fit
/// with it. The customization tray always edits the saved layout itself.
fn progressive_fit(
    layout: &mut Layout,
    standard: bool,
    fit: impl Fn(&Layout) -> OrdinaryBar,
) -> OrdinaryBar {
    let mut selected = fit(layout);
    if !standard || selected.zoom == 0. {
        return selected;
    }
    for group in [
        &[Item::Bookmark][..],
        &[Item::AddNote],
        &[Item::Undo, Item::Redo],
        &[Item::RotateLeft],
    ] {
        let mut trial = layout.clone();
        for &item in group {
            if trial.location(item).is_some() {
                continue;
            }
            if item == Item::RotateLeft {
                let pos = trial.right.iter().position(|&i| i == Item::RotateRight).unwrap();
                trial.right.insert(pos, item);
            } else if item == Item::Bookmark
                && let Some(pos) = trial.left.iter().position(|&i| i == Item::AddNote)
            {
                // An armed note can already be present below its usual threshold.
                trial.left.insert(pos, item);
            } else {
                trial.left.push(item);
            }
        }
        let candidate = fit(&trial);
        if candidate.zoom == 0. {
            break;
        }
        *layout = trial;
        selected = candidate;
    }
    selected
}

impl OrdinaryBar {
    /// The bar as drawn for a name whose ink fills its box.
    #[cfg(test)]
    fn fit(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
    ) -> Self {
        Self::fit_zoom(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            false,
        )
    }

    /// As [`Self::fit`], with the zoom pair of wish #187 allowed.
    #[cfg(test)]
    fn fit_zoom(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
    ) -> Self {
        Self::fit_search(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            zoom,
            None,
        )
    }

    /// As [`Self::fit_zoom`], with a search typed in the field (wish #188).
    #[cfg(test)]
    #[expect(clippy::too_many_arguments, reason = "Compare search fit with the title and visible control widths")]
    fn fit_search(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
        searching: Option<SearchSizes>,
    ) -> Self {
        let fit = Self::fit_with_priority(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            &[],
            zoom,
            searching,
        );
        let start = fit.name_start(layout, scale);
        let ink = (0., fit.title_width);
        fit.even(ink, start)
    }

    #[expect(clippy::too_many_arguments, reason = "Keep search priority independent of the available width")]
    fn fit_with_priority(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        keep_visible: &[Item],
        zoom_allowed: bool,
        searching: Option<SearchSizes>,
    ) -> Self {
        let idle = Self::fit_sized(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            keep_visible,
            zoom_allowed,
            SearchSizes::IDLE,
            false,
        );
        // Wish #188: while a search is typed, the field keeps room for the
        // word, ahead of the tools, which wait in the `…` menu instead. A
        // bar that shows only the Search button keeps it, so typing never
        // moves the text out from under the keyboard.
        match searching {
            Some(sizes) if idle.search_width > 0. => {
                let fit = Self::fit_sized(
                    width,
                    fullscreen,
                    scale,
                    natural,
                    title_floor,
                    layout,
                    keep_visible,
                    zoom_allowed,
                    sizes,
                    true,
                );
                if fit.search_width > 0. { fit } else { idle }
            }
            _ => idle,
        }
    }

    #[expect(clippy::too_many_arguments, reason = "Fit one candidate without changing the live toolbar")]
    fn fit_sized(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        keep_visible: &[Item],
        zoom_allowed: bool,
        sizes: SearchSizes,
        search_first: bool,
    ) -> Self {
        // Spend the first extra space on controls. A gentle ramp after
        // 1300 keeps enough room for the next tool as the window grows.
        let wide = ((width - 1300.) / 300.).clamp(0., 1.);
        let (small_gap, large_gap) = match scale {
            BarScale::Standard => (17., 23.),
            BarScale::Windowed => (23., 29.),
        };
        let raw_gap = small_gap + wide * (large_gap - small_gap);
        let gap = (raw_gap * 2.).round() / 2.;
        let margin: f32 = if width < 320. { 2. } else { 8. };
        let chrome = |gap: f32| {
            let more_with_gap = Glyph::More.width_at(scale) + gap;
            let more_width = more_with_gap.max(scale.points(component::TOOL_WIDTH));
            let tail = more_width - more_with_gap;
            let trailing = (margin - tail).max(if width < 320. { 2. } else { 5. });
            let leading = if fullscreen {
                margin
            } else {
                (GREEN_BUTTON_EDGE + gap / 2.)
                    .min(width - trailing - more_width)
                    .max(bar::NATIVE_BUTTON_ROOM)
            };
            (leading, trailing, more_width, tail)
        };
        let (leading, trailing, more_width, tail) = chrome(gap);

        // Use a smooth budget so rounding the drawn gap cannot hide a tool
        // or take space from the name as the window widens.
        let (l, t, m, _) = chrome(raw_gap);
        let budget = width - l - t - m - 12. + raw_gap / 2.;
        let cost = |item: Item| item.width_at(scale) + raw_gap;
        let find = Glyph::SearchTool.width_at(scale) + raw_gap;
        let space = NAME_SPACE.max(raw_gap / 2.);
        let rise_limit = natural
            .min(NAME_FIRST)
            .max(title_floor)
            .min(title_floor + NAME_RISE)
            - title_floor;
        let mut hide_order: Vec<_> = layout
            .tools()
            .filter(|item| matches!(item, Item::Markup(_)))
            .chain(
                customize::HIDE_ORDER
                    .into_iter()
                    .filter(|&item| layout.location(item).is_some()),
            )
            .collect();
        // Active temporary controls (e.g. Add Note after pressing N, or active
        // Laser) stay visible on narrow bars ahead of idle reading buttons.
        if !keep_visible.is_empty() {
            let mut promoted = Vec::new();
            hide_order.retain(|item| {
                if keep_visible.contains(item) {
                    promoted.push(*item);
                    false
                } else {
                    true
                }
            });
            hide_order.extend(promoted);
        }
        let mut keep = hide_order.iter().rev().peekable();
        let mut left = budget;
        let take = |left: &mut f32, cost: f32| {
            if *left < cost {
                return false;
            }
            *left -= cost;
            true
        };
        let icon = take(&mut left, find);
        let name = icon && take(&mut left, title_floor + space);
        let mut taken = 0;
        let mut rise = 0.;
        let mut pill = false;
        let mut search_taken = sizes.min;
        let pill_cost = sizes.min + 32. - space - find;
        if name && search_first {
            // The field first (expanding up to `sizes.basis` so clickable
            // Previous/Next arrows stay visible ahead of extra tools, wish #211),
            // then the kept tools, the name's rise and the other tools.
            pill = take(&mut left, pill_cost);
            if pill {
                let extra = left.min((sizes.basis - sizes.min).max(0.));
                left -= extra;
                search_taken += extra;
                let kept = KEPT.min(hide_order.len());
                while taken < kept && take(&mut left, cost(**keep.peek().unwrap())) {
                    keep.next();
                    taken += 1;
                }
                if taken == kept {
                    rise = left.min(rise_limit);
                    left -= rise;
                    if rise == rise_limit {
                        for item in keep {
                            let price = cost(*item);
                            if left < price {
                                break;
                            }
                            left -= price;
                            taken += 1;
                        }
                    }
                }
            }
        } else if name {
            let kept = KEPT.min(hide_order.len());
            while taken < kept && take(&mut left, cost(**keep.peek().unwrap())) {
                keep.next();
                taken += 1;
            }
            if taken == kept {
                rise = left.min(rise_limit);
                left -= rise;
                pill = rise == rise_limit && left >= pill_cost;
                if pill {
                    left -= pill_cost;
                    for item in keep {
                        let price = cost(*item);
                        if left < price {
                            break;
                        }
                        left -= price;
                        taken += 1;
                    }
                }
            }
        }
        // Back and Forward move as a pair: once Back has gone into ⋯,
        // Forward follows it rather than standing alone on the bar.
        let shown_from = hide_order.len() - taken;
        if taken > 0
            && hide_order[shown_from] == Item::Forward
            && shown_from > 0
            && hide_order[shown_from - 1] == Item::Back
        {
            taken -= 1;
        }
        let hidden = &hide_order[..hide_order.len() - taken];
        let compact = icon && !pill;
        let optical = budget - hide_order.iter().map(|item| cost(*item)).sum::<f32>();
        let (title_width, search_width) = if !name {
            (0., 0.)
        } else if !pill {
            (title_floor + rise, 0.)
        } else if !hidden.is_empty() {
            (title_floor + rise, search_taken)
        } else {
            Self::split(optical, natural, title_floor, sizes)
        };
        // Wish #187: Zoom Out and Zoom In before the name once every tool is
        // on the bar, the name and Search keep their full widths, and the
        // spaces stay generous. Narrower, they are the first to go.
        // Decided on the smooth gap, so the pair never flickers as the drawn
        // gap steps by half points while the window widens.
        let zoom_pair = Glyph::ZoomOut.width_at(scale) + Glyph::ZoomIn.width_at(scale);
        let zoom_room = optical - zoom_pair - 2. * raw_gap;
        let full_name = natural.min(NAME_CAP.max(title_floor));
        // Each of the four equal spaces, ink to ink, for a name whose ink
        // fills its box (the margins tools and the name already carry).
        let zoom_space = |title: f32| (zoom_room - title - sizes.cap + 12. + 1.5 * raw_gap) / 4.;
        let zoomed = (zoom_allowed
            && name
            && pill
            && hidden.is_empty()
            && zoom_space(full_name) >= ZOOM_SPACE)
            .then(|| {
                let (title, search) =
                    Self::split(zoom_room, natural, title_floor, sizes);
                // A long name grows past its usual width only while the
                // spaces keep their room.
                let rounding = (gap - raw_gap).max(0.) * (layout.tools().count() as f32 + 3.);
                let most = zoom_room - sizes.cap + 12. + 1.5 * raw_gap - 4. * ZOOM_SPACE - rounding;
                (title.min(most).max(full_name), search.max(sizes.cap))
            });
        let zoom = if zoomed.is_some() {
            zoom_pair + 2. * gap
        } else {
            0.
        };
        let (title_width, search_width) = zoomed.unwrap_or((title_width, search_width));

        let tools: f32 = layout
            .tools()
            .filter(|item| !hidden.contains(item))
            .map(|item| item.width_at(scale) + gap)
            .sum();
        let icon_slot = if compact {
            Glyph::SearchTool.width_at(scale) + gap
        } else {
            0.
        };
        let left_to_title = if name { 12. } else { 0. };
        let available =
            (width - leading - trailing - more_width - tools - zoom - icon_slot - left_to_title)
                .max(0.);
        let remaining = (available - title_width - search_width).max(0.);
        let between = if search_width == 0. {
            remaining
        } else if !hidden.is_empty() {
            NAME_SPACE.min(remaining)
        } else {
            (remaining / 2. + gap / 4.).min(remaining)
        };
        Self {
            leading,
            trailing,
            gap,
            tail,
            hidden: hidden.to_vec(),
            before_zoom: 0.,
            zoom,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
            compact,
        }
    }

    /// The reader, wish #145: "please make sure all versions and everything is
    /// equally spaced". The clear space from the last tool before the name
    /// to the name, from the name to Search (or its icon), and from Search to
    /// the first control after it are equal, ink to ink. `ink` is where the
    /// heading's ink starts and ends in its box. Tools count their symbols,
    /// not an active tool's tile, so nothing moves when a tool turns on.
    /// Only the free room moves; what fits is decided first. The name and
    /// Search start on whole Retina pixels, measured from `start`, where the
    /// space before the name begins.
    ///
    /// Wish #187: with the zoom pair before the name, the space from the
    /// last left-hand tool to Zoom Out joins them as a fourth equal space;
    /// Zoom Out and Zoom In sit at the ordinary tool pitch.
    fn even(mut self, ink: (f32, f32), start: f32) -> Self {
        if self.title_width <= 0. {
            return self;
        }
        let pixel = |x: f32| (x * 2.).round() / 2.;
        let half = self.gap / 2.;
        let free = self.left_to_title + self.remaining;
        // Margins between each space and the ink beside it.
        let before = half + ink.0;
        let icon = if self.compact { half } else { 0. };
        let to_search = self.title_width - ink.1 + icon;
        let after = icon + half;
        let (zoom_space, zoom_margin) = if self.zoom > 0. {
            (1., self.gap)
        } else {
            (0., 0.)
        };
        let each = (free + zoom_margin + before + to_search + after) / (3. + zoom_space);
        let before_zoom = if self.zoom > 0. {
            (pixel(start + each - zoom_margin) - start).clamp(0., free)
        } else {
            0.
        };
        let name_space_start = start + before_zoom + self.zoom;
        let free_after_zoom = free - before_zoom;
        // With four spaces, each place is rounded from where it ideally
        // falls, so the half-pixel roundings never add up on the last space.
        let drift = if self.zoom > 0. {
            before_zoom - (each - zoom_margin)
        } else {
            0.
        };
        let left = (pixel(name_space_start - drift + each - before) - name_space_start)
            .clamp(0., free_after_zoom);
        let name_end = name_space_start + left + self.title_width;
        let drift = if self.zoom > 0. {
            drift + left - (each - before)
        } else {
            0.
        };
        let between = (pixel(name_end - drift + each - to_search) - name_end)
            .clamp(0., free_after_zoom - left);
        self.before_zoom = before_zoom;
        self.left_to_title = left;
        self.between = between;
        self.remaining = free_after_zoom - left;
        self
    }

    /// Where the space before the name begins: after the window buttons'
    /// room and the visible left-hand tools.
    fn name_start(&self, layout: &Layout, scale: BarScale) -> f32 {
        self.leading
            + layout
                .left
                .iter()
                .filter(|item| !self.hidden.contains(item))
                .map(|item| item.width_at(scale) + self.gap)
                .sum::<f32>()
    }

    /// Once every tool is visible, keep the established name and Search split.
    fn split(optical: f32, natural: f32, floor: f32, sizes: SearchSizes) -> (f32, f32) {
        let min_gap = ((optical - floor - sizes.basis) / 2.).clamp(16., 28.);
        let text_room = optical - 2. * min_gap;
        let title_first = natural.min(NAME_FIRST).max(floor);
        let search = (text_room - title_first).clamp(sizes.min, sizes.basis);
        let title = natural
            .min(NAME_CAP.max(floor))
            .min(text_room - search)
            .max(floor);
        let search = (text_room - title).clamp(search, sizes.cap);
        // After Search has reached its cap, use the remaining room for
        // the name even just below the expanded toolbar threshold.
        let title = natural
            .min(WIDE_NAME_CAP)
            .min(text_room - search)
            .max(title);
        (title, search)
    }
}

/// Space between the parts of the search field.
const FIND_SPACING: f32 = 5.;
/// The search field's height before the bar's scale.
const FIND_HEIGHT: f32 = 28.;

/// Find Previous, Find Next and Clear answer over the field's whole height
/// and halfway to their neighbours, not only on their small symbols.
fn find_reach<'a>(control: Element<'a, Message>, scale: BarScale) -> Element<'a, Message> {
    ui::reach::reach(control, FIND_SPACING / 2., scale.points(FIND_HEIGHT)).into()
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
        Glyph::AddNote => (crate::fl!("reading-add-note"), Some(Action::Tool(crate::shortcuts::ToolKey::Note))),
        Glyph::Undo => (crate::fl!("pdf-undo"), Some(Action::Undo)),
        Glyph::Redo => (crate::fl!("pdf-redo"), Some(Action::Redo)),
        Glyph::Select => (crate::fl!("markup-tool-select"), Some(Action::Pointer(false))),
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
    };
    named(name, action)
}
impl PdfWindow {
    fn bar_message(&self, viewer: &PdfViewer, glyph: Glyph) -> Option<Message> {
        Some(match glyph {
            Glyph::Sidebar => Message::ShowSidebar(if self.sidebar.is_some() {
                None
            } else {
                Some(Sidebar::Thumbnails)
            }),
            Glyph::Back => {
                return viewer
                    .can_go_back()
                    .then_some(Message::Viewer(PdfMessage::Back));
            }
            Glyph::Forward => {
                return viewer
                    .can_go_forward()
                    .then_some(Message::Viewer(PdfMessage::Forward));
            }
            Glyph::Width => Message::Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            Glyph::Page => Message::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
            Glyph::Rotate => Message::PageAction(PageAction::RotateRight),
            Glyph::Pen => Message::ToggleMarkupBar,
            Glyph::Info => Message::ToggleInspector,
            Glyph::Share => return self.share_available().then_some(Message::ShowShareMenu),
            Glyph::Assistant => Message::OpenReadingAssistant,
            Glyph::More => {
                Message::Overflow((self.overflow != Some(Bar::Main)).then_some(Bar::Main))
            }
            Glyph::OneColumn => Message::ModeSelected(ModeChoice(ViewMode::Continuous)),
            Glyph::Split if self.active_split().is_some() => {
                Message::Reading(controls::Control::SplitOptions(true))
            }
            Glyph::Split => Message::ToggleSplitView,
            Glyph::TwoPages => Message::ModeSelected(ModeChoice(ViewMode::TwoPages)),
            Glyph::Bookmark | Glyph::Bookmarked => Message::ReadingShortcut(Action::ToggleBookmark),
            Glyph::AddNote => Message::ReadingAddNoteButton,
            Glyph::Undo => {
                return viewer
                    .edit
                    .history
                    .can_undo()
                    .then_some(Message::ReadingShortcut(Action::Undo));
            }
            Glyph::Redo => {
                return viewer
                    .edit
                    .history
                    .can_redo()
                    .then_some(Message::ReadingShortcut(Action::Redo));
            }
            Glyph::Select => Message::Edit(EditMessage::SetTool(crate::pdf::markup::Tool::Select)),
            Glyph::Hand => Message::ChooseReadingHand,
            Glyph::ZoomOut => Message::ReadingShortcut(Action::ZoomOut),
            Glyph::ZoomIn => Message::ReadingShortcut(Action::ZoomIn),
            Glyph::RotateLeft => Message::PageAction(PageAction::RotateLeft),
            Glyph::Laser => {
                return Some(Message::Laser(super::laser::Event::Button));
            }
            Glyph::Search | Glyph::SearchTool | Glyph::ClearSearch => return None,
        })
    }

    /// Full screen keeps the window's larger controls, so entering it
    /// does not change their size.
    fn bar_scale(&self) -> BarScale {
        if self.image_mode {
            BarScale::Standard
        } else {
            BarScale::Windowed
        }
    }

    pub(super) fn reading_bar_height(&self) -> f32 {
        match self.bar_scale() {
            BarScale::Standard => 46.,
            BarScale::Windowed => crate::title_bar_macos::PDF_BAR_HEIGHT,
        }
    }

    fn reading_tip(&self, viewer: &PdfViewer, glyph: Glyph) -> String {
        match glyph {
            Glyph::Split => bar::split::tip(self.active_split().is_some()),
            Glyph::Laser if self.laser.active => crate::fl!("laser-options"),
            Glyph::AddNote if viewer.edit.tool == crate::pdf::markup::Tool::Note => {
                crate::fl!("reading-note-stop")
            }
            _ => tip(glyph),
        }
    }

    fn reading_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        glyph: Glyph,
        gap: f32,
    ) -> Element<'a, Message> {
        let control = bar::glyph_button_with_tail(
            glyph,
            self.reading_tip(viewer, glyph),
            self.bar_message(viewer, glyph),
            self.glyph_active(viewer, glyph),
            gap,
            0.,
            self.bar_scale(),
            false,
        );
        if glyph == Glyph::Split && self.active_split().is_some() {
            return self.reading.split_options_card(control, Message::Reading, || {
                self.reading_panel(viewer, Panel::Split)
            });
        }
        self.with_laser_options(control, glyph, false)
    }

    fn with_laser_options<'a>(
        &'a self,
        control: Element<'a, Message>,
        glyph: Glyph,
        strip: bool,
    ) -> Element<'a, Message> {
        if glyph != Glyph::Laser {
            return control;
        }
        ui::popover::popover(
            control,
            (self.laser.options_open && self.strip_laser_options == strip).then(|| {
                container(super::laser::options_card(&self.laser).map(Message::Laser))
                    .padding([0, 8])
                    .into()
            }),
            Message::Laser(super::laser::Event::CloseOptions),
        )
    }

    fn glyph_active(&self, viewer: &PdfViewer, glyph: Glyph) -> bool {
        Self::reading_active(viewer, glyph)
            || match glyph {
                Glyph::Split => self.active_split().is_some(),
                Glyph::Sidebar => self.sidebar.is_some(),
                Glyph::AddNote => viewer.edit.tool == crate::pdf::markup::Tool::Note,
                Glyph::Pen => self.markup_bar,
                Glyph::Laser => self.laser.active,
                Glyph::Info => self.inspector.is_some(),
                Glyph::Assistant => self.assistant_shown,
                Glyph::More => self.overflow == Some(Bar::Main),
                _ => false,
            }
    }

    fn reading_active(viewer: &PdfViewer, glyph: Glyph) -> bool {
        (glyph == Glyph::Width && viewer.fit == Fit::Width)
            || (glyph == Glyph::Page && viewer.fit == Fit::Page)
            || (glyph == Glyph::OneColumn && viewer.mode == ViewMode::Continuous)
            || (glyph == Glyph::TwoPages && viewer.mode == ViewMode::TwoPages)
            || glyph == Glyph::Bookmarked
            || (viewer.edit.tool == crate::pdf::markup::Tool::Select
                && match glyph {
                    Glyph::Select => !viewer.hand_active(),
                    Glyph::Hand => viewer.hand_active(),
                    _ => false,
                })
    }
    pub(super) fn toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let suppress = ui::component::tooltips_suppressed();
        container(iced::widget::responsive(move |size| {
            ui::component::with_tooltips_suppressed(suppress, || {
                self.toolbar_at(viewer, size.width)
            })
        }))
        .width(Fill)
        .height(self.reading_bar_height())
        .align_y(Center)
        .style(bar::paper)
        .into()
    }
    fn heading_widths(&self, viewer: &PdfViewer, name: &str, page: &str) -> (f32, f32) {
        let current = self.page_input.as_deref().unwrap_or(page);
        let scale = self.bar_scale();
        let title_floor = PageLine::new(
            &crate::fl!("reading-page"),
            current,
            &crate::fl!("pdf-page-of", count = viewer.page_count()),
            scale,
        )
        .width
        .ceil();
        (
            name_width(name, name_size(scale)).ceil().max(title_floor),
            title_floor,
        )
    }

    fn arrangement_fit(&self, viewer: &PdfViewer, width: f32) -> Option<OrdinaryBar> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let (natural, _) = self.heading_widths(viewer, &name, &page);
        let usable = width - fullscreen::native_inset(self.fullscreen);
        if !self.image_mode && fullscreen::can_expand(usable, natural, self.bar_scale()) {
            return None;
        }
        Some(self.ordinary_fit(
            viewer,
            width,
            &name,
            &page,
            &self.reading_bar,
            &[],
            false,
            false,
        ))
    }

    /// The ordinary bar as drawn: what fits, then equal spaces around the
    /// name and Search (wish #145).
    #[expect(clippy::too_many_arguments, reason = "Measure a proposed layout including tools that must remain visible")]
    fn ordinary_fit(
        &self,
        viewer: &PdfViewer,
        width: f32,
        name: &str,
        page: &str,
        layout: &Layout,
        keep_visible: &[Item],
        zoom: bool,
        searching: bool,
    ) -> OrdinaryBar {
        let scale = self.bar_scale();
        let (natural, title_floor) = self.heading_widths(viewer, name, page);
        // Wish #187: not while marking up a photo, and not twice when the
        // reader has already put Zoom Out or Zoom In on the bar.
        let zoom = zoom
            && !self.image_mode
            && layout.location(Item::ZoomOut).is_none()
            && layout.location(Item::ZoomIn).is_none();
        let fit = OrdinaryBar::fit_with_priority(
            width,
            self.fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            keep_visible,
            zoom,
            (searching && !viewer.search.query.is_empty())
                .then(|| SearchSizes::searching(scale)),
        );
        let heading = self.heading_ink(viewer, name, page, fit.title_width);
        let start = fit.name_start(layout, scale);
        fit.even((heading.left, heading.right), start)
    }

    /// Where the heading's ink sits in its box: the shown (perhaps shortened)
    /// name over the page line.
    fn heading_ink(
        &self,
        viewer: &PdfViewer,
        name: &str,
        page: &str,
        title_width: f32,
    ) -> bar::HeadingInk {
        let scale = self.bar_scale();
        let size = name_size(scale);
        let shown = fit_text(name, size, title_width);
        let current = self.page_input.as_deref().unwrap_or(page);
        let line = PageLine::new(
            &crate::fl!("reading-page"),
            current,
            &crate::fl!("pdf-page-of", count = viewer.page_count()),
            scale,
        );
        let name_ink = ink(&shown, size, semibold()).unwrap_or((0., 0.));
        bar::HeadingInk::new(name_ink, size, Some(line.ink), page_size(scale))
    }

    fn arrangement_full_fit(
        &self,
        viewer: &PdfViewer,
        width: f32,
    ) -> Option<fullscreen::FullFit> {
        if self.image_mode {
            return None;
        }
        let inset = fullscreen::native_inset(self.fullscreen);
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let (natural, _) = self.heading_widths(viewer, &name, &page);
        let fit = fullscreen::fit_layout(
            width - inset,
            &name,
            natural,
            self.bar_scale(),
            &self.full_screen_bar,
            &[],
        )?;
        let heading = self.heading_ink(viewer, &name, &page, fit.title_width);
        Some(
            fit.in_window(self.fullscreen)
                .even((heading.left, heading.right)),
        )
    }

    fn ordinary_glyph(&self, viewer: &PdfViewer, item: Item) -> Glyph {
        if item == Item::Bookmark && self.bookmarks.iter().any(|b| b.page == viewer.current) {
            Glyph::Bookmarked
        } else {
            item.glyph()
        }
    }

    fn placed_tool<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        placement: customize::Placement,
        arranged: Option<&Customizing>,
        gap: f32,
    ) -> Element<'a, Message> {
        let item = placement.item;
        let width = placement.width;
        if let Some(state) = arranged {
            let selected = state.selected == Some(item) && !state.strip_selected;
            let dragging = state.active_drag().is_some();
            let source = state.active_drag().is_some_and(|drag| {
                drag.item == Some(item) && matches!(drag.source, customize::Source::Bar(..))
            });
            let button = if let Item::Markup(mark) = item {
                let face = markup_ui::capsules::strip_preview(
                    self, mark, viewer, false, true, false, width,
                );
                let tile = container(face)
                    .center_x(width)
                    .center_y(32.)
                    .style(move |theme| {
                        let bg = if source {
                            Color::TRANSPARENT
                        } else {
                            bar::field(theme)
                        };
                        container::Style::default().background(bg).border(
                            iced::border::rounded(8.)
                                .width(if selected { 1.75 } else { 0. })
                                .color(bar::accent(theme)),
                        )
                    });
                bar::hover(
                    iced::widget::mouse_area(tile).interaction(iced::mouse::Interaction::Grab),
                    self.tool_name(item),
                )
            } else {
                bar::arranged_glyph(
                    self.ordinary_glyph(viewer, item),
                    width,
                    0.,
                    self.bar_scale(),
                    bar::Arrangement::Tool {
                        selected,
                        dragging,
                        source,
                    },
                )
            };
            #[cfg(test)]
            return container(button)
                .id(layout_tests::arranged_tool_id(item))
                .into();
            #[cfg(not(test))]
            return button;
        }
        match item {
            Item::Markup(mark) => self.main_markup_button(viewer, mark, width, false),
            _ => self.reading_button(viewer, self.ordinary_glyph(viewer, item), gap),
        }
    }

    /// A reading command placed on the marking strip uses its normal state,
    /// shortcut and document message, including page-target checks.
    pub(super) fn strip_reading_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        item: Item,
        named: bool,
        width: f32,
        in_more: bool,
    ) -> Element<'a, Message> {
        let glyph = self.ordinary_glyph(viewer, item);
        let selected = self.glyph_active(viewer, glyph);
        let mut face = iced::widget::Row::new()
            .spacing(4)
            .align_y(Center)
            .push(glyph.image());
        if named {
            face = face.push(label(item.label()).size(11.).wrapping(text::Wrapping::None));
        }
        let action = match glyph {
            Glyph::Laser if in_more => Some(Message::Laser(super::laser::Event::Toggle)),
            Glyph::Laser => Some(Message::StripLaser),
            Glyph::AddNote if in_more && selected => Some(Message::StopReadingNote),
            _ => self.bar_message(viewer, glyph),
        };
        let control = button(container(face).center_x(Fill).center_y(30.))
            .height(30.)
            .padding([0, 5])
            .width(width)
            .on_press_maybe(action)
            .style(move |theme, status| {
                if in_more {
                    bar::menu_row_style(theme, status, selected)
                } else {
                    bar::choice_style(theme, status, selected)
                }
            });
        let control = bar::hover(
            ui::bound::Bound::new(item, control),
            self.reading_tip(viewer, glyph),
        );
        if in_more {
            control
        } else {
            self.with_laser_options(control, glyph, true)
        }
    }

    pub(super) fn toolbar_at<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let scale = self.bar_scale();
        let (natural, _) = self.heading_widths(viewer, &name, &page);
        if !self.image_mode
            && let Some(row) = self.expanded_bar(viewer, width, &name, &page, natural)
        {
            self.expanded_bar_shown.set(true);
            self.search_compact.set(false);
            self.search_open.set(false);
            return row;
        }
        self.expanded_bar_shown.set(false);
        if viewer.reading_pointer.get() != super::super::viewer::ReadingPointer::KeyHand {
            viewer
                .reading_pointer
                .set(super::super::viewer::ReadingPointer::Hidden);
        }
        let arranged = self
            .customizing
            .as_ref()
            .filter(|state| state.target == customize::TargetBar::Window);
        // A currently armed tool must remain reachable even below its
        // usual width threshold, including on a customized toolbar.
        let need_temp_laser = self.laser.active
            && arranged.is_none()
            && !self.image_mode
            && self.reading_bar.location(Item::Laser).is_none()
            && !self.visible_on_strip(Item::Laser.on_strip(), width);
        let note_active_windowed = viewer.edit.tool == crate::pdf::markup::Tool::Note
            && !self.markup_bar
            && arranged.is_none()
            && !self.image_mode
            && self.reading_bar.location(Item::AddNote).is_none();
        let need_fullscreen_note = self.fullscreen
            && arranged.is_none()
            && !self.image_mode
            && self.reading_bar.location(Item::AddNote).is_none();
        let need_bar_note = note_active_windowed || need_fullscreen_note;
        let mut layout = self.reading_bar.clone();
        if need_bar_note {
            layout.left.push(Item::AddNote);
        }
        if need_temp_laser {
            let pos = layout.right.iter().position(|&i| i == Item::MarkUp).unwrap_or(layout.right.len());
            layout.right.insert(pos, Item::Laser);
        }
        let mut keep_visible = Vec::new();
        if arranged.is_none() {
            if self.active_split().is_some() {
                // Also make an exit available on layouts saved before Split View.
                if layout.location(Item::Split).is_none() {
                    layout.left.insert(0, Item::Split);
                }
                keep_visible.push(Item::Split);
            }
            if viewer.edit.tool == crate::pdf::markup::Tool::Note || need_fullscreen_note {
                keep_visible.push(Item::AddNote);
            }
            if self.laser.active {
                keep_visible.push(Item::Laser);
            }
        }
        let standard = arranged.is_none() && !self.image_mode && self.reading_bar.is_standard()
            && (!self.fullscreen || self.full_screen_bar.is_standard());
        let fit = progressive_fit(&mut layout, standard, |bar_layout| {
            self.ordinary_fit(
                viewer, width, &name, &page, bar_layout, &keep_visible,
                arranged.is_none(), arranged.is_none(),
            )
        });
        let bar_layout = &layout;
        let zones = place_zones(&fit, bar_layout, scale);
        let OrdinaryBar {
            leading,
            trailing,
            gap,
            tail,
            hidden,
            before_zoom,
            zoom,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
            compact,
        } = fit;
        self.search_compact.set(compact);
        if !compact {
            self.search_open.set(false);
        }
        let button = |placement| self.placed_tool(viewer, placement, arranged, gap);
        // Keep saved custom placements intact. On the standard bar the
        // progressive tools share the zoom pair's group before the title.
        let mut leading_tools = zones.left;
        let mut middle = Vec::new();
        if standard && zoom > 0.
            && let Some(index) = leading_tools.iter().position(|p| matches!(p.item, Item::Bookmark | Item::AddNote))
        {
            middle = leading_tools.split_off(index);
        }
        let buttons =
            iced::widget::Row::with_children(leading_tools.into_iter().map(button)).align_y(Center);
        let mut row = iced::widget::Row::new()
            .align_y(Center)
            .push(iced::widget::opaque(buttons));
        if zoom > 0. {
            // Wish #187: Zoom Out and Zoom In, just before the name.
            let pair = iced::widget::row![
                self.reading_button(viewer, Glyph::ZoomOut, gap),
                self.reading_button(viewer, Glyph::ZoomIn, gap),
            ]
            .extend(middle.into_iter().map(button))
            .align_y(Center);
            row = row
                .push(space().width(before_zoom))
                .push(iced::widget::opaque(pair));
        }
        let mut row = row
            .push(space().width(left_to_title))
            .push(if title_width > 0. {
                self.reading_heading(viewer, &name, &page, title_width, arranged.is_some())
            } else {
                space().into()
            })
            .push(space().width(between))
            .push(if search_width > 0. {
                iced::widget::opaque(self.reading_search(
                    viewer,
                    search_width,
                    true,
                    arranged.is_some(),
                    StatusAttach::Below,
                ))
            } else if compact {
                // Wish #145: the Search icon sits where Search does, with the
                // same equal spaces beside it.
                if arranged.is_some() {
                    bar::arranged_glyph(
                        Glyph::SearchTool,
                        Glyph::SearchTool.width_at(scale) + gap,
                        0.,
                        scale,
                        bar::Arrangement::Fixed,
                    )
                } else {
                    self.compact_search(viewer, gap)
                }
            } else {
                space().into()
            })
            .push(space().width(remaining - between));
        for placement in zones.right {
            // Disabled Undo and Redo still occupy native no-drag slots.
            // Match the left-hand group and keep presses off the title surface.
            row = row.push(iced::widget::opaque(button(placement)));
        }
        let more = if arranged.is_some() {
            bar::arranged_glyph(
                Glyph::More,
                Glyph::More.width_at(scale) + gap + tail,
                tail,
                scale,
                bar::Arrangement::Fixed,
            )
        } else {
            let missing = if self.overflow == Some(Bar::Main) {
                bar_layout
                    .tools()
                    .filter(|item| hidden.contains(item))
                    .chain(
                        Layout::standard()
                            .tools()
                            .filter(|&item| bar_layout.location(item).is_none()),
                    )
                    // The permanent rows and layout control already offer these commands.
                    .filter(|item| {
                        !matches!(
                            item,
                            Item::Undo
                                | Item::Redo
                                | Item::RotateLeft
                                | Item::Bookmark
                                | Item::OnePage
                                | Item::TwoPages
                                | Item::Split
                                | Item::Laser
                                | Item::AddNote
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.more_button(viewer, missing, gap, tail, false)
        };
        row = row.push(more);
        let controls = container(row)
            .padding(iced::Padding::default().left(leading).right(trailing))
            .height(Fill)
            .align_y(Center);
        iced::widget::stack![self.reading_title_surface(), controls].into()
    }

    fn reading_heading<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        name: &str,
        page: &str,
        title_width: f32,
        inert: bool,
    ) -> Element<'a, Message> {
        let size = name_size(self.bar_scale());
        let shown = fit_text(name, size, title_width);
        let shortened = shown != name;
        let title = label(shown)
            .font(semibold())
            .size(size)
            .shaping(text::Shaping::Advanced)
            .wrapping(text::Wrapping::None)
            .style(|t| text::Style {
                color: Some(bar::title(t)),
            });
        let clickable: Element<'a, Message> = if self.image_mode || inert {
            title.into()
        } else {
            let anchor = bar::title_drag(
                iced::widget::opaque(
                    button(title)
                        .padding(0)
                        .style(|_, _| button::Style::default())
                        .on_press(Message::ToggleNamePopover),
                ),
                (!self.image_mode && !inert && self.name_popover.is_none())
                    .then_some(Message::DragDocumentTitle),
            );
            let dismissible = !self.rename_in_progress();
            let panel = self
                .name_popover
                .as_ref()
                .map(|popover| self.name_popover_panel(popover));
            name_popover::anchored_popover(
                anchor,
                panel,
                name_popover::Placement::Name {
                    bar_bottom: self.reading_bar_height(),
                },
                dismissible,
                Message::CloseNamePopover,
            )
        };
        let clickable = if shortened && !inert && self.name_popover.is_none() {
            let page_height = bar::line_metrics(page_size(self.bar_scale()), ui::font::TEXT).height;
            bar::title_hover(clickable, name.to_owned(), page_height)
        } else {
            clickable
        };
        let heading = iced::widget::column![clickable, self.page_subtitle(viewer, page, inert)]
            .align_x(iced::Left);
        let heading: Element<'_, Message> = if self.image_mode || inert {
            heading.into()
        } else {
            bar::title_tile(
                heading.into(),
                self.name_popover.is_some(),
                self.bar_scale(),
                self.heading_ink(viewer, name, page, title_width),
            )
        };
        container(ui::drag_region::no_drag(heading))
            .width(title_width.max(0.))
            .into()
    }

    pub(super) fn reading_title_surface(&self) -> Element<'_, Message> {
        // Controls see the press first. Leave the outermost five points
        // free for AppKit’s top and corner resize hit regions.
        let background = iced::widget::mouse_area(space().width(Fill).height(Fill));
        let background = if self.fullscreen || self.customizing.is_some() {
            background
        } else {
            background.on_press(Message::ReadingBarPressed)
        };
        container(background)
            .padding(iced::Padding::default().top(5).left(5).right(5))
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn page_subtitle<'a>(
        &'a self,
        viewer: &PdfViewer,
        page: &str,
        inert: bool,
    ) -> Element<'a, Message> {
        let current = self.page_input.as_deref().unwrap_or(page);
        let scale = self.bar_scale();
        let (before, after) = (
            crate::fl!("reading-page"),
            crate::fl!("pdf-page-of", count = viewer.page_count()),
        );
        let line = PageLine::new(&before, current, &after, scale);
        let small = |s| {
            label(s)
                .size(page_size(scale))
                .wrapping(text::Wrapping::None)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
        };
        let focused = self.page_input.is_some();
        let number = text_input("", current)
            .size(page_size(scale))
            .padding(0)
            .width(line.number_width)
            .id(self.page_input_id.clone())
            .style(move |t, s| {
                let mut style = bar::search_input_style(t, s);
                let active = focused || matches!(s, text_input::Status::Focused { .. });
                style.value = if active {
                    bar::title(t)
                } else {
                    bar::paper_hint(t)
                };
                style.selection = bar::selection_fill(t);
                style
            });
        // "of" is placed by its ink, so it may sit over the editable
        // number's spare cursor room; text does not take presses.
        let number = if inert {
            page_field::display(number)
        } else {
            page_field::leaving(
                number
                    .on_input(Message::PageInputChanged)
                    .on_submit(Message::PageInputSubmitted),
                Message::PageInputLeft,
                Some(Message::PageInputFocused),
            )
        };
        let number = if inert {
            number
        } else {
            bar::page_input_pill(number, focused, line.pill_left, line.pill_right)
        };
        let focus = |label| -> Element<'_, Message> {
            if inert {
                small(label).into()
            } else {
                iced::widget::mouse_area(small(label))
                    .on_press(Message::PageInputFocused)
                    .interaction(iced::mouse::Interaction::Text)
                    .into()
            }
        };
        let line = iced::widget::stack![
            iced::widget::row![focus(before), space().width(line.gap_before), number]
                .align_y(Center),
            iced::widget::row![space().width(line.after_x), focus(after)].align_y(Center),
        ]
        .width(line.width);
        if inert {
            line.into()
        } else {
            bar::hover(
                iced::widget::mouse_area(line)
                    .on_press(Message::PageInputFocused)
                    .interaction(iced::mouse::Interaction::Text),
                named(crate::fl!("menu-go-to-page"), Some(Action::GoToPage)),
            )
        }
    }
    fn compact_search<'a>(&'a self, viewer: &'a PdfViewer, gap: f32) -> Element<'a, Message> {
        use unicode_segmentation::UnicodeSegmentation;

        let shown = self.search_dropdown_shown();
        let query = viewer.search.query.trim();
        let tip = if shown || query.is_empty() {
            tip(Glyph::SearchTool)
        } else {
            let mut graphemes = query.graphemes(true);
            let mut query: String = graphemes.by_ref().take(40).collect();
            if graphemes.next().is_some() {
                query.push('…');
            }
            crate::fl!(
                "reading-search-active",
                query = query,
                status = search_status(&viewer.search)
            )
        };
        let height = self.reading_bar_height();
        let anchor = container(bar::glyph_button_with_tail(
            Glyph::SearchTool,
            tip,
            Some(Message::SearchDropdown(!shown)),
            shown || !query.is_empty(),
            gap,
            0.,
            self.bar_scale(),
            false,
        ))
        .center_y(height);
        let scale = self.bar_scale();
        let panel = shown.then(|| {
            iced::widget::responsive(move |viewport| {
                let width = (viewport.width - 16.).clamp(12., 356.);
                container(self.reading_search(
                    viewer,
                    width - 12.,
                    true,
                    false,
                    StatusAttach::InPanel,
                ))
                    .padding(6)
                    .style(move |t| bar::search_drop_surface(t, scale))
                    .into()
            })
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
        });
        if self.sidebar == Some(Sidebar::Search) {
            // A press on a result folds the floating field and still
            // reaches the row. Escape closes the temporary panel too.
            let top = height + 4. + if self.tab_row.get() { bar::TAB_ROW_HEIGHT } else { 0. };
            return bar::popover::anchored_popover_escape(
                anchor,
                panel,
                bar::popover::Placement::Search { top },
                true,
                Message::FoldFindField,
                Message::SearchDropdown(false),
            );
        }
        if self.tab_row.get() {
            // Wish #201: under the tab row, so the shown tab's name and
            // close button stay in sight while a search is open.
            let top = self.reading_bar_height() + 4. + ui::reading::TAB_ROW_HEIGHT;
            return ui::reading::popover::anchored_popover(
                anchor,
                panel,
                ui::reading::popover::Placement::Search { top },
                true,
                Message::SearchDropdown(false),
            );
        }
        ui::popover::popover(anchor, panel, Message::SearchDropdown(false))
    }

    fn reading_search<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        clear: bool,
        inert: bool,
        attach: StatusAttach,
    ) -> Element<'a, Message> {
        let scale = self.bar_scale();
        let search = &viewer.search;
        let input = text_input(
            crate::i18n::lasting(crate::fl!("pdf-search")),
            &search.query,
        )
        .id(self.search_id.clone())
        .size(scale.points(11.5))
        .padding(0)
        .width(Fill)
        .align_x(ui::dir::input_align(&search.query))
        .style(bar::search_input_style);
        let input = if inert {
            page_field::display(input)
        } else {
            page_field::search(
                input,
                !search.query.is_empty(),
                |q| Message::Viewer(PdfMessage::SearchChanged(q)),
                Some((self.search_focused, Message::SearchFocusChanged)),
                self.search_keys(),
            )
        };
        // Wish #188: the typed word comes first; what does not fit beside
        // it steps aside (see [`SearchRoom`]).
        let searching = !search.query.trim().is_empty();
        let status_line = searching.then(|| search_status(search));
        let parts = if search.query.is_empty() {
            SearchParts {
                icon: true,
                arrows: false,
                status: false,
            }
        } else {
            let status = status_line.as_deref().map_or(0., |line| {
                measure(line, SEARCH_STATUS_SIZE, crate::ui::font::TEXT).ceil()
            });
            let query_width =
                measure(&search.query, scale.points(11.5), crate::ui::font::TEXT).ceil() + 2.;
            SearchRoom::new(scale).fit(
                width,
                query_width,
                searching && !search.matches.is_empty(),
                clear,
                status,
                attach == StatusAttach::Below,
            )
        };
        // The magnifier's place stays when it steps aside, so the field
        // keeps its spot in the row and with it the keyboard.
        let magnifier: Element<'a, Message> = if parts.icon {
            Glyph::Search.image_at(scale)
        } else {
            iced::widget::Space::new().width(0.).into()
        };
        let mut row = iced::widget::row![magnifier, input]
            .align_y(Center)
            .spacing(FIND_SPACING);
        if search.query.is_empty() {
            if width >= SEARCH_BASIS
                && let Some(keys) = crate::shortcuts::label(Action::Find)
            {
                row = row.push(label(keys).size(scale.points(10.5)));
            }
        } else {
            let total = search.matches.len();
            if parts.status
                && let Some(line) = status_line.clone()
            {
                row = row.push(status_text(line, !inert && total > 0));
            }
            // With no matches there is nothing to step through, so only Clear stays.
            if parts.arrows {
                for (icon, action, msg) in [
                    (
                        Icon::KeyboardArrowUp,
                        Action::FindPrevious,
                        PdfMessage::PreviousMatch,
                    ),
                    (
                        Icon::KeyboardArrowDown,
                        Action::FindNext,
                        PdfMessage::NextMatch,
                    ),
                ] {
                    let arrow = bar::find_arrow(
                        icon::icon(icon, scale.points(14.)).into(),
                        (!inert && total > 0).then_some(Message::Viewer(msg)),
                        scale,
                    );
                    let arrow = if inert {
                        arrow
                    } else {
                        bar::hover(
                            arrow,
                            named(
                                if action == Action::FindNext {
                                    crate::fl!("menu-find-next")
                                } else {
                                    crate::fl!("menu-find-previous")
                                },
                                Some(action),
                            ),
                        )
                    };
                    row = row.push(find_reach(arrow, scale));
                }
            }
            if clear {
                let control = bar::find_arrow(
                    Glyph::ClearSearch.image_at_opacity(scale, 0.55),
                    (!inert).then_some(Message::ClearSearch),
                    scale,
                );
                let control = if inert {
                    control
                } else {
                    bar::hover(
                        ui::bound::Bound::new(Glyph::ClearSearch, control),
                        tip(Glyph::ClearSearch),
                    )
                };
                row = row.push(find_reach(control, scale));
            }
        }
        let focused = self.search_focused && !inert;
        let search = container(row)
            .width(width)
            .clip(true)
            .height(scale.points(FIND_HEIGHT))
            .align_y(Center)
            .padding([0, 8])
            .style(move |t| {
                let (border_width, border_color) = if focused {
                    (1.5, bar::search_focus_ring(t))
                } else {
                    (1., bar::search_outline(t))
                };
                container::Style::default()
                    .background(bar::field(t))
                    .color(bar::field_hint(t))
                    .border(
                        iced::border::rounded(scale.points(8.))
                            .width(border_width)
                            .color(border_color),
                    )
            });
        let search: Element<'a, Message> = ui::drag_region::no_drag(if inert || clear {
            search.into()
        } else {
            bar::hover(search, tip(Glyph::Search))
        });
        // A status with no room in the field hangs under it, so a search
        // always says what happened.
        let status = status_line
            .filter(|_| !parts.status)
            .map(|line| status_row(line, scale, !inert && !viewer.search.matches.is_empty()));
        match (status, attach) {
            (None, _) => search,
            (Some(status), StatusAttach::Below) if !inert => {
                ui::reading::popover::attached_below(search, Some(status), 1.)
            }
            (Some(status), _) => iced::widget::column![search, status]
                .width(width)
                .into(),
        }
    }

    fn more_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        hidden: Vec<Item>,
        gap: f32,
        tail: f32,
        expanded: bool,
    ) -> Element<'a, Message> {
        let key = Glyph::More;
        let open = self.overflow == Some(Bar::Main);
        let anchor = bar::glyph_button_with_tail(
            key,
            tip(key),
            self.bar_message(viewer, key),
            open,
            gap,
            tail,
            self.bar_scale(),
            false,
        );
        let height = self.reading_bar_height();
        // Anchor the menu to the whole bar and scroll it in the remaining height.
        let anchor = container(anchor).center_y(height);
        let menu = (self.overflow == Some(Bar::Main)).then(|| {
            iced::widget::responsive(move |viewport| {
                container(self.reading_menu(viewer, &hidden, expanded))
                    .max_height((viewport.height - height - POPOVER_GAP).max(0.))
                    .into()
            })
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
        });
        // Keep More open after toggling page layout, undo/redo, rotate or
        // bookmarking; sheet/dialog rows dismiss it explicitly, and clicking
        // outside or pressing Escape still closes it.
        name_popover::anchored_popover(
            anchor,
            menu,
            name_popover::Placement::More,
            true,
            Message::Overflow(None),
        )
    }

    fn reading_menu<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        hidden: &[Item],
        expanded: bool,
    ) -> Element<'a, Message> {
        let commands = self
            .reading
            .commands(
                self.open_menu.is_open() || self.menu == Some(Menu::Pages)
                    || self.markup_option_in_more,
            );
        let divider = || container(super::tips::rule()).padding([3, 0]);
        let heading = |name| {
            label(name)
                .size(bar::MENU_HEADING_SIZE)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
        };
        // Wide enough that every command fits on one line.
        let mut items = iced::widget::Column::new().width(236);
        // Back to Start in one step, first in the menu.
        items = items
            .push(
                commands.help(
                    menu_row(
                        icon::icon(Icon::GridView, 15),
                        crate::fl!("menu-start-screen"),
                        space(),
                        false,
                    )
                    .on_press(Message::StartScreen),
                    "View recent documents and choose a file to open.",
                ),
            )
            .push(divider());
        let mut hidden_reading: Vec<_> = hidden
            .iter()
            .copied()
            .filter(|item| !matches!(item, Item::Markup(_)))
            .map(|item| self.ordinary_glyph(viewer, item))
            .collect();
        // Moving the button that opens Markup onto its own row must
        // never strand the user with that row closed.
        let target = if expanded {
            customize::TargetBar::FullScreen
        } else {
            customize::TargetBar::Window
        };
        if !self.main_has(target, Item::MarkUp)
            && self.markup_layout.items.contains(&Item::MarkUp.on_strip())
        {
            hidden_reading.push(Glyph::Pen);
        }
        if !hidden_reading.is_empty() {
            let mut rows = iced::widget::Column::new().spacing(2);
            let tile_width = (236. - 4. - 6. * 2.) / 7.;
            for tools in hidden_reading.chunks(7) {
                let mut strip = iced::widget::Row::new().spacing(2);
                for &glyph in tools {
                    let active = self.glyph_active(viewer, glyph);
                    let message = if glyph == Glyph::Laser {
                        Some(Message::Laser(super::laser::Event::Toggle))
                    } else if glyph == Glyph::AddNote
                        && viewer.edit.tool == crate::pdf::markup::Tool::Note
                    {
                        Some(Message::StopReadingNote)
                    } else {
                        self.bar_message(viewer, glyph)
                    };
                    strip = strip.push(bar::boxed_glyph(
                        glyph,
                        tip(glyph),
                        message,
                        active,
                        tile_width,
                        BarScale::Standard,
                    ));
                }
                for _ in tools.len()..7 {
                    strip = strip.push(space().width(tile_width));
                }
                rows = rows.push(strip);
            }
            let tools = container(rows).padding(2).style(|t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::border::rounded(9))
            });
            items = items
                .push(heading(crate::fl!("reading-tools")))
                .push(space().height(2))
                .push(tools)
                .push(divider());
        }
        for &item in hidden {
            if let Item::Markup(mark) = item {
                items = items.push(self.main_markup_button(viewer, mark, 228., true));
            }
        }
        if hidden.iter().any(|i| matches!(i, Item::Markup(_))) {
            items = items.push(divider());
        }
        let history = &viewer.edit.history;
        let bookmarked = self.bookmarks.iter().any(|b| b.page == viewer.current);
        // Everyday commands stay at the top level. Groups open to the side.
        items = items
            .push(
                commands.pair(
                    (
                        Icon::Undo,
                        crate::fl!("pdf-undo"),
                        Action::Undo,
                        history
                            .can_undo()
                            .then_some(Message::ReadingShortcut(Action::Undo)),
                    ),
                    (
                        Icon::Redo,
                        crate::fl!("pdf-redo"),
                        Action::Redo,
                        history
                            .can_redo()
                            .then_some(Message::ReadingShortcut(Action::Redo)),
                    ),
                ),
            )
            .push(commands.help(
                command_row(
                    if bookmarked {
                        super::bookmarks_ui::filled_bookmark()
                    } else {
                        icon::icon(Icon::Bookmark, 15)
                    },
                    if bookmarked {
                        crate::fl!("reading-bookmarked")
                    } else {
                        crate::fl!("reading-bookmark")
                    },
                    Action::ToggleBookmark,
                    Some(Message::ReadingShortcut(Action::ToggleBookmark)),
                    bookmarked,
                ),
                if bookmarked {
                    "Remove the shortcut to this page from Bookmarks."
                } else {
                    "Keep a shortcut to this page in Bookmarks."
                },
            ))
            .push(divider());
        if !self.image_mode {
            let pages = if viewer.mode == ViewMode::TwoPages {
                crate::fl!("pdf-view-two-pages")
            } else {
                crate::fl!("reading-one-page")
            };
            let split = self.active_split().is_some();
            let group = |panel, value: &str| {
                self.reading
                    .flyout(panel, value, true, Message::Reading, |p| {
                        self.reading_panel(viewer, p)
                    })
            };
            items = items
                .push(group(Panel::Layout, &pages))
                .push(group(
                    Panel::Paper,
                    &controls::paper_name(viewer.paper_mode()),
                ))
                .push(group(Panel::Split, if split { "On" } else { "" }));
        }
        items = items
            .push(self.reading.locks_row(Message::Reading, true))
            .push(self.page_tools(viewer))
            .push(divider());
        if !self.image_mode {
            let laser_active = self.laser.active;
            items = items.push(
                commands.laser(
                    menu_row(
                        bar::laser_icon(
                            15,
                            if laser_active {
                                bar::SymbolTint::Active
                            } else {
                                bar::SymbolTint::Ink
                            },
                        ),
                        crate::fl!("laser-pointer"),
                        label(
                            crate::shortcuts::label(crate::shortcuts::Action::LaserPointer)
                                .unwrap_or_default(),
                        )
                        .size(bar::MENU_SHORTCUT_SIZE)
                        .style(|t| text::Style {
                            color: Some(bar::paper_hint(t)),
                        }),
                        laser_active,
                    )
                    .on_press(Message::Laser(super::laser::Event::Toggle)),
                    laser_active,
                ),
            );
            let note_active = viewer.edit.tool == crate::pdf::markup::Tool::Note;
            let note_icon: Element<'_, Message> = if note_active {
                icon::icon(Icon::StickyNote, 15)
                    .style(|t| text::Style {
                        color: Some(bar::accent(t)),
                    })
                    .into()
            } else {
                icon::icon(Icon::StickyNote, 15).into()
            };
            items = items
                .push(
                    commands.help(
                        menu_row(
                            note_icon,
                            if note_active {
                                crate::fl!("reading-note-stop")
                            } else {
                                crate::fl!("reading-add-note")
                            },
                            label(
                                crate::shortcuts::label(crate::shortcuts::Action::Tool(
                                    crate::shortcuts::ToolKey::Note,
                                ))
                                .unwrap_or_default(),
                            )
                            .size(bar::MENU_SHORTCUT_SIZE)
                            .style(|t| text::Style {
                                color: Some(bar::paper_hint(t)),
                            }),
                            note_active,
                        )
                        .on_press(if note_active {
                            Message::StopReadingNote
                        } else {
                            Message::ReadingAddNoteButton
                        }),
                        if note_active {
                            "Stop adding notes and return to reading."
                        } else {
                            "Click the page where you want to leave a note."
                        },
                    ),
                )
                .push(divider());
        }
        items = items
            .push(bar::open_menu::open_file_row(
                &self.open_menu,
                &self.recent_files,
                9.,
                Message::OpenMenu,
            ))
            .push(commands.pair(
                (
                    Icon::FileExport,
                    crate::fl!("menu-export"),
                    Action::Export,
                    Some(Message::PageAction(PageAction::Export)),
                ),
                (
                    Icon::Print,
                    crate::fl!("menu-print"),
                    Action::Print,
                    self.print_available().then_some(Message::Print),
                ),
            ))
            .push(divider());
        items = items.push(
            commands.help(
                menu_row(
                    icon::icon(Icon::Tune, 15),
                    crate::fl!("toolbar-customize"),
                    space(),
                    false,
                )
                .on_press(Message::Customize(Customize::Open)),
                "Choose which tools appear on the toolbar.",
            ),
        );
        items = items.push(divider()).push(if self.image_mode {
            commands.row(
                Icon::Settings,
                crate::fl!("menu-settings"),
                &crate::shortcuts::label(Action::Settings).unwrap_or_default(),
                Some(Message::OpenSettings),
                "Change how Cove looks and works.",
            )
        } else {
            commands.footer(Message::Tips(true), Message::OpenSettings)
        });
        // A short window scrolls the menu; horizontal padding sits inside the
        // scroller so the 3-pt scrollbar sits in its own 9-pt lane beside the
        // rows instead of covering the tools strip or shortcut hints.
        let scroll = scrollable(container(items).padding([0, 9]))
            .direction(iced::widget::scrollable::Direction::Vertical(
                iced::widget::scrollable::Scrollbar::new()
                    .width(3)
                    .scroller_width(3)
                    .margin(3),
            ))
            .height(Length::Shrink)
            .style(|theme, status| {
                let mut style = style::scrollbar(theme, status);
                super::reading_scroll::transparent(&mut style);
                style
            });
        container(super::reading_scroll::decorate(
            scroll,
            super::reading_scroll::Kind::Menu,
        ))
        .padding([9, 0])
        .style(bar::menu_surface)
        .into()
    }
}
impl PdfWindow {
    /// The arrow and the submenu use the same side.
    fn page_tools<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let open = self.menu == Some(Menu::Pages);
        let chevron = Icon::ChevronLeft;
        let pinned = self.page_tools_pinned;
        let row = menu_row(
            icon::icon(Icon::Stacks, 15),
            crate::fl!("reading-page-tools"),
            icon::icon(chevron, 15).style(move |theme| text::Style {
                color: Some(if pinned {
                    bar::accent(theme)
                } else {
                    bar::paper_hint(theme)
                }),
            }),
            open,
        )
        .on_press(Message::PinPageTools);
        // Keep the same mouse_area node across open/closed states so clicking
        // Page tools to unpin does not reset hover state and reopen on MouseUp.
        let anchor: Element<'_, Message> = if open {
            iced::widget::mouse_area(row).into()
        } else {
            iced::widget::mouse_area(row)
                .on_enter(Message::Menu(Some(Menu::Pages)))
                .into()
        };
        let content = open.then(|| {
            let can_delete = viewer.target_pages().len() < viewer.page_count();
            let rows = self.page_entries(viewer).into_iter().filter_map(|entry| {
                let ui::dropdown::Entry::Item {
                    icon,
                    label,
                    message,
                    ..
                } = entry
                else {
                    return None;
                };
                let leading: Element<'_, Message> = icon
                    .map(|glyph| icon::icon(glyph, 15).into())
                    .unwrap_or_else(|| space().into());
                let enabled = !self.page_commands_wait()
                    && match &message {
                        Message::PageAction(PageAction::Delete) => can_delete,
                        Message::PageAction(PageAction::Paste) => self.can_paste_pages(),
                        Message::PageAction(PageAction::Crop) => self.can_crop(),
                        Message::PageAction(PageAction::Redact) => self.can_apply_redactions(),
                        _ => true,
                    };
                let separate = matches!(
                    message,
                    Message::PageAction(
                        PageAction::InsertBlank | PageAction::Copy | PageAction::Crop
                    )
                );
                let help = match &message {
                    Message::PageAction(action) => match action {
                        PageAction::RotateLeft => {
                            "Turn the current or selected pages a quarter turn to the left."
                        }
                        PageAction::RotateRight => {
                            "Turn the current or selected pages a quarter turn to the right."
                        }
                        PageAction::InsertBlank => {
                            "Add a blank page after the current page or selection."
                        }
                        PageAction::InsertFile => {
                            "Insert pages from a file after the current page or selection."
                        }
                        PageAction::Copy => {
                            "Copy the current or selected pages for pasting into a PDF."
                        }
                        PageAction::Paste => {
                            "Insert copied pages after the current page or selection."
                        }
                        PageAction::Crop => "Trim the page to the area you selected.",
                        PageAction::SelectAll => "Select every page of this PDF in the sidebar.",
                        PageAction::Delete => "Remove the current or selected pages from this PDF.",
                        PageAction::Redact => {
                            "Review the marked areas before removing their contents."
                        }
                        PageAction::Export => "Save a separate copy with your changes.",
                    },
                    Message::ReadingShortcut(Action::RecognizeText) => {
                        "Find words in a scanned page so you can select and search them."
                    }
                    _ => "",
                };
                let row = menu_row(leading, label, space(), false)
                    .on_press_maybe(enabled.then_some(message));
                let command = if help.is_empty() {
                    row.into()
                } else {
                    controls::explain(row, help)
                };
                Some(if separate {
                    iced::widget::column![doc::divider(), command].into()
                } else {
                    command
                })
            });
            container(
                scrollable(iced::widget::Column::with_children(rows).width(Fill))
                    .height(Length::Shrink),
            )
            .width(Fill)
            .padding(6)
            .style(bar::menu_surface)
            .into()
        });
        name_popover::anchored_popover(
            anchor,
            content,
            name_popover::Placement::Submenu {
                pinned,
                width: bar::popover::PAGE_TOOLS_WIDTH,
                inset: 9.,
            },
            true,
            Message::LeavePageTools,
        )
    }
}
impl PdfWindow {
    /// Choices stay visible beside the menu so their checks can move.
    fn reading_panel<'a>(&'a self, viewer: &'a PdfViewer, panel: Panel) -> Element<'a, Message> {
        use crate::ui::reading::controls::choice_row;
        use prev_store::settings::WidthMargins;
        let send = Message::Reading;
        let key = |action| crate::shortcuts::label(action).unwrap_or_default();
        let rows = match panel {
            Panel::Layout => {
                let two = viewer.mode == ViewMode::TwoPages;
                // A locked zoom keeps its scale, so the fits wait for Unlock.
                let free = !self.reading.locks.zoom;
                let fit = |icon, name: String, action: Action, on: bool, help: &'static str| {
                    controls::explain(
                        choice_row(
                            icon,
                            name,
                            &key(action),
                            on,
                            free.then_some(Message::ReadingShortcut(action)),
                        ),
                        help,
                    )
                };
                let margin = |name: String, value: WidthMargins| {
                    controls::explain(
                        choice_row(
                            Icon::WidthNormal,
                            name,
                            "",
                            self.width_margins == value,
                            Some(Message::WidthMarginsChosen(value)),
                        ),
                        controls::margin_help(value),
                    )
                };
                iced::widget::column![
                    controls::explain(
                        choice_row(
                            Icon::Draft,
                            crate::fl!("reading-one-page"),
                            &key(Action::Layout(controls::Layout::OnePage)),
                            !two,
                            Some(Message::ModeSelected(ModeChoice(ViewMode::Continuous))),
                        ),
                        "Show a single column of pages as you scroll."
                    ),
                    controls::explain(
                        choice_row(
                            Icon::TwoPager,
                            crate::fl!("pdf-view-two-pages"),
                            &key(Action::Layout(controls::Layout::TwoPages)),
                            two,
                            Some(Message::ModeSelected(ModeChoice(ViewMode::TwoPages))),
                        ),
                        "Read consecutive pages side by side in this PDF."
                    ),
                    doc::divider(),
                    doc::menu_label(controls::ZOOM_HEADING.into()),
                    fit(
                        Icon::FitWidth,
                        crate::fl!("menu-fit-width"),
                        Action::FitWidth,
                        viewer.fit == Fit::Width,
                        "Fill the available width, leaving your chosen margins.",
                    ),
                    fit(
                        Icon::FitPage,
                        crate::fl!("reading-fit-page"),
                        Action::ZoomToFit,
                        viewer.fit == Fit::Page,
                        "Show the entire page in the available space.",
                    ),
                    fit(
                        Icon::OneToOne,
                        crate::fl!("menu-actual-size"),
                        Action::ActualSize,
                        viewer.fit == Fit::Zoom(1.),
                        "Return this PDF to 100% zoom.",
                    ),
                    doc::divider(),
                    doc::menu_label(crate::fl!("settings-width-margins")),
                    margin(crate::fl!("settings-width-edge"), WidthMargins::Edge),
                    margin(crate::fl!("settings-width-small"), WidthMargins::Small),
                    margin(crate::fl!("settings-width-wide"), WidthMargins::Wide),
                    margin(crate::fl!("settings-width-extra-wide"), WidthMargins::ExtraWide),
                    doc::divider(),
                    self.reading.speed_section(send),
                ]
            }
            Panel::Paper => controls::paper_rows(viewer.paper_mode(), |mode| {
                Message::ReadingShortcut(Action::Paper(mode))
            }),
            Panel::Split => self.reading.split_rows(
                controls::SplitActions {
                    active: self.active_split(),
                    orient: Message::ToggleSplitOrientation,
                    swap: Some(Message::WindowAction(Action::SwapSides)),
                    link: Some(if self.reading.comparison.is_some() {
                        Message::WindowAction(Action::LinkScrolling)
                    } else {
                        Message::LinkScrolling
                    }),
                },
                send,
            ),
            Panel::Locks => unreachable!("shared reading controls own these rows"),
            // Photo groups; a PDF never opens them.
            Panel::Display | Panel::Tools | Panel::Backdrop => iced::widget::Column::new(),
        };
        controls::panel(panel, rows)
    }
}

/// An everyday `…` command with its shortcut, disabled (shortcut dimmed)
/// when it cannot run. A filled bookmark tints its row.
fn command_row<'a>(
    icon: impl Into<Element<'a, Message>>,
    name: String,
    action: Action,
    message: Option<Message>,
    filled: bool,
) -> Element<'a, Message> {
    let key = crate::shortcuts::label(action).unwrap_or_default();
    let enabled = message.is_some();
    ui::bound::Bound::new(
        action,
        menu_row(
            icon,
            name,
            label(key)
                .size(bar::MENU_SHORTCUT_SIZE)
                .style(move |t| text::Style {
                    color: Some(bar::document::row_hint(t, enabled)),
                }),
            false,
        )
        .style(move |theme, status| {
            let mut style = bar::menu_row_style(theme, status, false);
            if filled {
                style.text_color = bar::accent(theme);
            }
            style
        })
        .on_press_maybe(message),
    )
    .into()
}
/// One row of the reading menu: a 15-point icon, its name in 12 points and
/// anything trailing (a shortcut or an arrow) at the right edge.
fn menu_row<'a>(
    icon: impl Into<Element<'a, Message>>,
    name: String,
    trailing: impl Into<Element<'a, Message>>,
    open: bool,
) -> iced::widget::Button<'a, Message> {
    let icon = container(icon.into()).width(15).center_x(15);
    button(
        iced::widget::row![
            icon,
            label(name).size(12).wrapping(text::Wrapping::None),
            space::horizontal(),
            trailing.into()
        ]
        .align_y(Center)
        .height(Fill)
        .spacing(7),
    )
    .width(Fill)
    .height(26.)
    .padding([0, 7])
    .style(move |t, s| bar::menu_row_style(t, s, open))
}
/// The search status in the secondary text colour (never the accent).
fn status_text<'a>(status: String, clickable: bool) -> Element<'a, Message> {
    let count = label(status)
        .size(SEARCH_STATUS_SIZE)
        .wrapping(iced::widget::text::Wrapping::None)
        .style(|t| iced::widget::text::Style {
            color: Some(bar::ink(t)),
        });
    if !clickable {
        return count.into();
    }
    bar::hover(
        iced::widget::button(count)
            .padding(0)
            .style(|_, _| iced::widget::button::Style::default())
            .on_press(Message::ReadingShortcut(Action::ShowAllResults)),
        named("Show All Results".into(), Some(Action::ShowAllResults)),
    )
}

/// The status row attached under a narrow search field: the field's fill
/// and outline, square on top where it meets the field.
fn status_row<'a>(status: String, scale: BarScale, clickable: bool) -> Element<'a, Message> {
    let radius = scale.points(8.);
    container(status_text(status, clickable))
        .height(SEARCH_STATUS_ROW)
        .align_y(Center)
        .padding([0., 8.])
        .style(move |t| {
            container::Style::default()
                .background(bar::field(t))
                .border(iced::Border {
                    color: bar::search_outline(t),
                    width: 1.,
                    radius: iced::border::Radius {
                        top_left: 0.,
                        top_right: 0.,
                        bottom_right: radius,
                        bottom_left: radius,
                    },
                })
        })
        .into()
}

pub(crate) fn search_status(search: &crate::pdf::viewer::SearchState) -> String {
    // Running Find again after a page edit: keep showing the match that
    // was current until it is back.
    if let Some((current, total)) = search.held_count() {
        return crate::fl!("pdf-search-match", current = current, total = total);
    }
    let total = search.matches.len();
    let current = search.current.map_or(0, |i| i + 1);
    if let Some((done, pages)) = search.ocr_scanning {
        if total == 0 {
            if done == 0 {
                // Still waiting for the first page's picture to be read.
                return crate::fl!("pdf-searching");
            }
            // "Searching page 3 of 12…": says which scanned page is being
            // read, so it is never taken for a match count like "3 of 12".
            return crate::fl!("pdf-searching-page", page = done, pages = pages);
        }
        return crate::fl!("pdf-search-match-more", current = current, total = total);
    }
    match (total, search.finished) {
        (0, true) => crate::fl!("reading-no-matches"),
        (0, false) => crate::fl!("pdf-searching"),
        (_, true) => crate::fl!("pdf-search-match", current = current, total = total),
        (_, false) => crate::fl!("pdf-search-match-more", current = current, total = total),
    }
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

/// The file name: 15 points in the PDF window and full screen (the reader asked
/// for it smaller than the straight 1.35 scale), semibold.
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

use scramble_ui::font::measure_at as measure;

#[cfg(test)]
mod layout_tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text;

    /// D1: while scanned pages are read for Find, the status names the page
    /// being searched ("Searching page 3 of 12…"), so it cannot be mistaken
    /// for the match count; once matches exist it is the count, as before.
    #[test]
    fn scanned_page_search_names_the_page_not_a_count() {
        let mut search = crate::pdf::viewer::SearchState::default();
        search.query = "enzyme".into();
        search.ocr_scanning = Some((3, 12));
        let status = search_status(&search);
        assert_eq!(status, "Searching page 3 of 12…");
        assert!(!status.contains("pages") && status.matches('…').count() == 1);
        search.matches = [(0, Default::default()), (1, Default::default())].into();
        search.current = Some(0);
        assert_eq!(search_status(&search), "1 of 2+");
        search.ocr_scanning = None;
        search.finished = true;
        assert_eq!(search_status(&search), "1 of 2");
    }

    #[test]
    fn long_names_keep_their_first_and_last_graphemes_and_pdf_extension() {
        load_fonts();
        let font = semibold();
        let name = "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition.pdf";
        for room in [59., 84., 100., 200., 240., 320.] {
            let shown = fit_text(name, 12.5, room);
            let (start, end) = shown.split_once('…').unwrap();
            assert!(name.starts_with(start) && name.ends_with(end));
            // The first letter stays before the ending's letters do (the
            // wish 188 checker found "…ort.pdf" hard to place); the ending
            // keeps "ion.pdf" whenever the first letter fits with it.
            assert!(!start.is_empty() || name_width("D…n.pdf", 12.5) > room);
            assert!(end.ends_with("n.pdf") && measure(&shown, 12.5, font) <= room);
            if name_width("D…ion.pdf", 12.5) <= room {
                assert!(end.ends_with("ion.pdf"));
            }
            if room >= 200. {
                assert!(end.ends_with("Edition.pdf"));
            }
        }
        let name = "👩‍🏫é assignments from the spring semester.PDF";
        let shown = fit_text(name, 12.5, 100.);
        assert!(shown.starts_with("👩‍🏫") && shown.ends_with(".PDF"));
        assert!(fit_text(name, 12.5, 112.).starts_with("👩‍🏫é"));
        assert_eq!(fit_text(name, 12.5, 950.), name);
        assert_eq!(fit_text(name, 12.5, 0.), "");
    }

    fn load_fonts() {
        for file in ui::reading::fonts() {
            iced::advanced::graphics::text::font_system()
                .write()
                .unwrap()
                .load_font(file);
        }
    }
    const SHORT: &str = "Coastal survey.pdf";
    const LONG: &str = "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition.pdf";
    pub(super) fn arranged_tool_id(item: Item) -> Id {
        Id::from(format!("test-arranged-tool-{}", item.key()))
    }

    #[test]
    fn rendered_buttons_match_drop_geometry() {
        use crate::pdf::window::tests::open_test_pdf;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Operation;
        use iced::{Rectangle, Size};
        use iced_runtime::user_interface::UserInterface;

        struct Bounds(Vec<(Id, Rectangle)>);
        impl Operation for Bounds {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
                if let Some(id) = id {
                    self.0.push((id.clone(), bounds));
                }
            }
        }

        load_fonts();
        let (_dir, mut pdf) = open_test_pdf();
        pdf.customizing = Some(Default::default());
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        for layout in customize::tests::custom_layouts() {
            pdf.reading_bar = layout;
            for (width, full) in [
                (613., false),
                (889., false),
                (1150., false),
                (1280., false),
                (1512., false),
                (1728., false),
                (1312., true),
                (1512., true),
            ] {
                pdf.set_fullscreen(full);
                let expanded = width >= 1280.;
                let target = if expanded {
                    customize::TargetBar::FullScreen
                } else {
                    customize::TargetBar::Window
                };
                pdf.customizing = Some(Customizing::for_target(target));
                let viewer = pdf.viewer().unwrap();
                let height = pdf.reading_bar_height();
                let geometry = if expanded {
                    assert!(pdf.arrangement_fit(viewer, width).is_none());
                    let fit = pdf.arrangement_full_fit(viewer, width).unwrap();
                    customize::full_geometry(
                        width,
                        &fit,
                        &pdf.full_screen_bar,
                        pdf.bar_scale(),
                        height,
                    )
                } else {
                    assert!(pdf.arrangement_full_fit(viewer, width).is_none());
                    let fit = pdf.arrangement_fit(viewer, width).unwrap();
                    customize::geometry(width, &fit, &pdf.reading_bar, pdf.bar_scale(), height)
                };
                let mut view = UserInterface::build(
                    pdf.toolbar(viewer),
                    Size::new(width, height),
                    Default::default(),
                    &mut renderer,
                );
                let mut measured = Bounds(Vec::new());
                view.operate(&renderer, &mut measured);
                assert_eq!(measured.0.len(), geometry.tools.len());
                for (item, expected) in geometry.tools {
                    let id = arranged_tool_id(item);
                    let actual = measured.0.iter().find(|(key, _)| *key == id).unwrap().1;
                    for (actual, expected) in [
                        (actual.x, expected.x),
                        (actual.y, expected.y),
                        (actual.width, expected.width),
                        (actual.height, expected.height),
                    ] {
                        assert!(
                            (actual - expected).abs() <= 0.001,
                            "{width}, {item:?}: {actual} vs {expected}"
                        );
                    }
                }
            }
        }
    }

    fn floor(scale: BarScale) -> f32 {
        PageLine::new("Page", "1", "of 12", scale).width.ceil()
    }

    #[test]
    fn narrowing_never_widens_the_name_or_brings_back_a_tool() {
        for scale in [BarScale::Windowed, BarScale::Standard] {
            let floors: &[f32] = if scale == BarScale::Windowed {
                &[58., 69., 78., 99.]
            } else {
                &[60., 67., 85.]
            };
            for fullscreen in [false, true] {
                for &floor in floors {
                    for natural in [floor, 129., 166., 747.] {
                        let standard = Layout::standard();
                        let mut last =
                            OrdinaryBar::fit(320., fullscreen, scale, natural, floor, &standard);
                        for quarter in 1281..=8800 {
                            let width = quarter as f32 / 4.;
                            let row = OrdinaryBar::fit(
                                width, fullscreen, scale, natural, floor, &standard,
                            );
                            assert!(
                                row.title_width + 0.001 >= last.title_width,
                                "{width} / {floor} / {natural}"
                            );
                            assert!(
                                row.search_width + 0.001 >= last.search_width,
                                "{width} / {floor} / {natural}"
                            );
                            assert!(row.hidden.len() <= last.hidden.len(), "{width}");
                            assert!(last.search_width == 0. || !row.compact, "{width}");
                            assert!(!row.hidden.iter().any(|item| item.glyph() == Glyph::More));
                            assert!((0. ..=row.remaining).contains(&row.between));
                            let gaps = place_zones(&row, &standard, scale);
                            let right = gaps
                                .right
                                .last()
                                .map_or(gaps.right_start, |p| p.start + p.width);
                            // The Search icon now sits before the right-hand
                            // tools (wish #145), inside `right_start`.
                            let end = right
                                + Glyph::More.width_at(scale)
                                + row.gap
                                + row.tail
                                + row.trailing;
                            assert!((end - width).abs() < 0.01, "{end} vs {width}");
                            if width >= 420. && scale == BarScale::Windowed {
                                assert!(
                                    row.title_width >= floor
                                        && (row.compact || row.search_width >= 90.)
                                );
                            }
                            last = row;
                        }
                    }
                }
            }
        }
    }

    /// The reader, wish #145: "please make sure all versions and everything is
    /// equally spaced". With a name whose ink fills its box, the spaces from
    /// the last left tool to the name, from the name to Search (or its icon)
    /// and from Search to the next control are equal, ink to ink.
    fn assert_even(row: &OrdinaryBar, at: &str) {
        let half = row.gap / 2.;
        let icon = if row.compact { half } else { 0. };
        let spaces = [
            half + row.left_to_title,
            row.between + icon,
            icon + row.remaining - row.between + half,
        ];
        let (low, high) = spaces
            .iter()
            .fold((f32::INFINITY, 0_f32), |(l, h), &s| (l.min(s), h.max(s)));
        // The name and Search start on whole Retina pixels.
        assert!(high - low <= 0.75, "{at}: spaces {spaces:?}");
    }

    /// Wish #187, the reader, 10 Dec: "also with wide enough normal windows give
    /// me zoom in and out on the left side of title and search bar please
    /// centered good space. make sure all sizes look good aswell for all
    /// diff file formats." Zoom Out and Zoom In sit just before the name;
    /// the space before them, from them to the name, from the name to
    /// Search and from Search to the next tool are equal and generous. The
    /// pair comes once, stays as the window widens, and is the first thing
    /// to go when it narrows; without it the bar is exactly as before.
    fn scale_name(scale: BarScale) -> &'static str {
        match scale {
            BarScale::Standard => "standard",
            BarScale::Windowed => "windowed",
        }
    }

    #[test]
    fn zoom_pair_appears_once_with_four_equal_generous_spaces() {
        let layout = Layout::standard();
        let mut table = String::new();
        for scale in [BarScale::Windowed, BarScale::Standard] {
            for fullscreen in [false, true] {
                for natural in [69., 129., 166., 240., 747.] {
                    let mut first = None;
                    for width in 380..=2400 {
                        let width = width as f32;
                        let plain =
                            OrdinaryBar::fit(width, fullscreen, scale, natural, 69., &layout);
                        let row = OrdinaryBar::fit_zoom(
                            width, fullscreen, scale, natural, 69., &layout, true,
                        );
                        let at = format!(
                            "{} full={fullscreen} {natural} at {width}",
                            scale_name(scale)
                        );
                        if row.zoom == 0. {
                            assert!(first.is_none(), "{at}: the pair went away after {first:?}");
                            // Without the pair nothing else moves.
                            for (a, b) in [
                                (row.title_width, plain.title_width),
                                (row.search_width, plain.search_width),
                                (row.left_to_title, plain.left_to_title),
                                (row.between, plain.between),
                                (row.remaining, plain.remaining),
                            ] {
                                assert!((a - b).abs() < 0.001, "{at}: {a} vs {b}");
                            }
                            assert_eq!(row.hidden, plain.hidden, "{at}");
                            continue;
                        }
                        first.get_or_insert(width);
                        assert!(row.hidden.is_empty() && !row.compact, "{at}");
                        let pair = Glyph::ZoomOut.width_at(scale)
                            + Glyph::ZoomIn.width_at(scale)
                            + 2. * row.gap;
                        assert!((row.zoom - pair).abs() < 0.001, "{at}");
                        // The name and Search keep their full widths.
                        assert!(
                            row.title_width >= plain.title_width.min(NAME_CAP) - 0.01,
                            "{at}: name {} vs {}",
                            row.title_width,
                            plain.title_width
                        );
                        assert!(row.search_width >= SEARCH_CAP - 0.01, "{at}");
                        let half = row.gap / 2.;
                        let spaces = [
                            half + row.before_zoom + half,
                            half + row.left_to_title,
                            row.between,
                            row.remaining - row.between + half,
                        ];
                        let (low, high) = spaces
                            .iter()
                            .fold((f32::INFINITY, 0_f32), |(l, h), &s| (l.min(s), h.max(s)));
                        assert!(high - low <= 0.75, "{at}: spaces {spaces:?}");
                        assert!(low >= ZOOM_SPACE - 0.75, "{at}: spaces {spaces:?}");
                        // Everything adds up to the window.
                        let tools: f32 = layout
                            .tools()
                            .map(|item| item.width_at(scale) + row.gap)
                            .sum();
                        let more = (Glyph::More.width_at(scale) + row.gap)
                            .max(scale.points(component::TOOL_WIDTH));
                        let sum = row.leading
                            + tools
                            + row.before_zoom
                            + row.zoom
                            + row.left_to_title
                            + row.title_width
                            + row.search_width
                            + row.remaining
                            + more
                            + row.trailing;
                        assert!((sum - width).abs() < 0.01, "{at}: {sum}");
                    }
                    table.push_str(&format!(
                        "{} full={fullscreen} name {natural}: pair from {first:?}\n",
                        scale_name(scale)
                    ));
                    assert!(
                        first.is_some(),
                        "{} {natural}: never shown",
                        scale_name(scale)
                    );
                }
            }
        }
        println!("{table}");
    }

    #[test]
    fn the_smallest_window_keeps_search_more_and_a_small_name() {
        let scale = BarScale::Windowed;
        let layout = Layout::standard();
        for natural in [129., 166., 747., 69.] {
            let row = OrdinaryBar::fit(420., false, scale, natural, 69., &layout);
            let zones = place_zones(&row, &layout, scale);
            assert!(row.compact);
            assert_eq!((row.leading, row.trailing, row.gap), (90.5, 5., 23.));
            assert_eq!(
                row.hidden.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
                HIDE_FIRST[1..8]
            );
            assert_eq!(row.title_width, 89_f32.min(natural));
            let left_end = zones.left.last().map(|p| p.start + p.width).unwrap();
            assert!((left_end - 198.).abs() <= 2., "left_end={left_end}");
            // Wish #145: the Search icon sits beside the name with equal
            // spaces; More still ends the bar at 361.
            assert!(zones.right.is_empty());
            assert!(
                (zones.right_start - 361.).abs() <= 2.,
                "More at {}",
                zones.right_start
            );
            assert_even(&row, &format!("420 {natural}"));
        }
    }

    #[test]
    fn split_is_optional_and_hides_first_unless_active() {
        assert_eq!(customize::HIDE_ORDER[0], Item::Split);
        assert_eq!(HIDE_FIRST[0], Glyph::Split);
        let mut layout = Layout::standard();
        assert_eq!(layout.location(Item::Split), None);
        assert_eq!(customize::FullLayout::standard().location(Item::Split), None);
        layout.right.push(Item::Split);
        for width in [420., 612., 712.] {
            let fit = |keep: &[Item]| OrdinaryBar::fit_with_priority(
                width, false, BarScale::Windowed, 150., 69., &layout, keep, true, None,
            );
            assert_eq!(fit(&[]).hidden.first(), Some(&Item::Split));
            assert!(!fit(&[Item::Split]).hidden.contains(&Item::Split));
        }
    }

    #[test]
    fn thresholds_at_elis_widths() {
        // Verify compact-to-expanded transition occurs cleanly around 468 pt
        // (tolerating +/- 2 pt across macOS 15 vs newer SF Symbols widths).
        let first_uncompact = (460..=480)
            .find(|&w| {
                !OrdinaryBar::fit(
                    w as f32,
                    false,
                    BarScale::Windowed,
                    166.,
                    69.,
                    &Layout::standard(),
                )
                .compact
            })
            .expect("compact search should expand near 468 pt");
        assert!(
            (466..=472).contains(&first_uncompact),
            "first_uncompact={first_uncompact}"
        );
        for (width, compact, hidden) in [
            (420., true, 7),
            (474., false, 7),
            (512., false, 6),
            (552., false, 5),
            (592., false, 4),
            (613., false, 4),
            (632., false, 3),
            (674., false, 2),
            (712., false, 1),
            (756., false, 0),
        ] {
            let row = OrdinaryBar::fit(
                width,
                false,
                BarScale::Windowed,
                166.,
                69.,
                &Layout::standard(),
            );
            assert_eq!(
                (row.compact, row.hidden.len()),
                (compact, hidden),
                "{width}"
            );
            if hidden > 0 {
                assert!(row.title_width >= 89. && row.title_width < 90., "{width}");
                assert_eq!(row.search_width, if compact { 0. } else { 90. });
            } else {
                assert!(row.title_width >= 89., "{width}");
                assert!(row.search_width >= 90., "{width}");
            }
        }
    }

    #[test]
    fn progressive_tools_fit_at_every_window_width() {
        for fullscreen in [false, true] {
            for natural in [130., 720.] {
                let scale = BarScale::Windowed;
                let mut last = 0;
                let mut reveals = 0;
                for w in 760..=1650 {
                    let width = w as f32;
                    let mut layout = Layout::standard();
                    let fit = progressive_fit(&mut layout, true, |l| {
                        OrdinaryBar::fit_zoom(width, fullscreen, scale, natural, 69., l, true)
                    });
                    let count = layout.tools().count() - fit.hidden.len() + 2 * usize::from(fit.zoom > 0.);
                    assert!(count >= last, "{w}: {last} -> {count}");
                    if count > last && last > 0 {
                        reveals += 1;
                        assert!(count - last <= 2);
                    }
                    last = count;
                    assert!(fit.gap <= 29. && fit.title_width >= 69. && fit.search_width >= 90.);
                    assert_eq!(layout.location(Item::Undo).is_some(), layout.location(Item::Redo).is_some());
                    let placed = place_zones(&fit, &layout, scale);
                    let end = placed.right.last().unwrap();
                    assert!((end.start + end.width + Glyph::More.width_at(scale)
                        + fit.gap + fit.tail + fit.trailing - width).abs() < 0.01);
                    assert_even(&fit, &format!("{width}"));
                }
                assert!(reveals >= 4);
                let mut wide = Layout::standard();
                progressive_fit(&mut wide, true, |l| {
                    OrdinaryBar::fit_zoom(1900., fullscreen, scale, natural, 69., l, true)
                });
                assert_eq!(&wide.left[3..], &customize::FullLayout::DEFAULT_MIDDLE[2..]);
                assert_eq!(wide.right, customize::FullLayout::DEFAULT_RIGHT);
            }
        }
        let mut custom = Layout::standard();
        custom.right.retain(|&i| i != Item::Share);
        let saved = custom.clone();
        progressive_fit(&mut custom, false, |l| {
            OrdinaryBar::fit_zoom(1600., false, BarScale::Windowed, 160., 69., l, true)
        });
        assert_eq!(custom, saved);
    }

    #[test]
    fn wide_windows_preserve_the_previous_name_and_search_budget() {
        let layout = Layout::standard();
        let first_full = (750..900)
            .find(|&w| {
                OrdinaryBar::fit(w as f32, false, BarScale::Windowed, 166., 69., &layout)
                    .hidden
                    .is_empty()
            })
            .unwrap();
        for width in (first_full..900)
            .chain((900..=1500).step_by(15))
            .chain([1512, 1728])
        {
            for natural in [69., 129., 166., 747.] {
                let width = width as f32;
                let scale = BarScale::Windowed;
                let row = OrdinaryBar::fit(width, false, scale, natural, 69., &layout);
                let old = previous_fit(width, false, scale, natural, 69., &layout);
                assert_eq!(row.hidden, old.hidden, "{width}");
                // At least as much space for both fields as before, with
                // the recovered room available to progressive_fit.
                assert!(row.gap <= old.gap);
                assert!(row.title_width >= old.title_width - 0.01, "{width}");
                assert!(row.search_width >= old.search_width - 0.01, "{width}");
                assert_even(&row, &format!("{width}"));
            }
        }
    }

    fn previous_fit(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
    ) -> OrdinaryBar {
        let wide = ((width - 900.) / 600.).clamp(0., 1.);
        let (small_gap, large_gap) = match scale {
            BarScale::Standard => (17., 32.),
            BarScale::Windowed => (23., 43.),
        };
        let raw_gap = small_gap + wide * (large_gap - small_gap);
        let gap = (raw_gap * 2.).round() / 2.;
        let margin: f32 = if width < 320. { 2. } else { 8. };
        let budget = |gap: f32, margin: f32, tiny: bool| {
            let more_with_gap = Glyph::More.width_at(scale) + gap;
            let more_width = more_with_gap.max(scale.points(component::TOOL_WIDTH));
            let tail = more_width - more_with_gap;
            let trailing = (margin - tail).max(if tiny { 2. } else { 5. });
            // Each button supplies half a gap on either side of its ink.
            let leading = if fullscreen {
                margin
            } else {
                (GREEN_BUTTON_EDGE + gap / 2.)
                    .min(width - trailing - more_width)
                    .max(bar::NATIVE_BUTTON_ROOM)
            };
            (
                leading,
                trailing,
                tail,
                width - leading - trailing - more_width,
            )
        };
        let (leading, trailing, tail, inner) = budget(gap, margin, width < 320.);
        // A half-point spacing step across a long custom bar can briefly
        // make a tool reappear as the window narrows. Reserve the largest
        // rounding error continuously for fitting while keeping the painted
        // gaps on half points. The standard bar keeps its original thresholds.
        let (fitting_gap, fitting_inner) = if layout.is_standard() {
            (gap, inner)
        } else {
            let fitting_gap = (raw_gap + 0.25).min(large_gap);
            (fitting_gap, budget(fitting_gap, 8., false).3)
        };
        let hide_order: Vec<_> = customize::HIDE_ORDER
            .into_iter()
            .filter(|&item| layout.location(item).is_some())
            .collect();
        let free = |hidden: &[Item], inner, gap| {
            inner
                - layout
                    .tools()
                    .filter(|item| !hidden.contains(item))
                    .map(|item| item.width_at(scale) + gap)
                    .sum::<f32>()
        };
        // The first right button supplies half an icon gap on Search's right.
        let fit_free = |hidden: &[Item]| free(hidden, fitting_inner, fitting_gap);
        let room_for_text = |hidden: &[Item]| fit_free(hidden) - 12. + fitting_gap / 2.;
        let mut count = 0;
        // Buttons leave before Search hits its narrowest or the filename loses
        // room for a readable prefix plus extension alongside the page line.
        let title_min = title_floor.max(76.);
        while count < hide_order.len().saturating_sub(3)
            && room_for_text(&hide_order[..count]) < title_min + SEARCH_MIN + 32.
        {
            count += 1;
        }
        let has_search = room_for_text(&hide_order[..count]) >= title_floor + SEARCH_MIN + 32.;
        let has_title = has_search || fit_free(&hide_order[..count]) >= title_floor + 12.;
        while count < hide_order.len() && fit_free(&hide_order[..count]) < 0. {
            count += 1;
        }
        let hidden = &hide_order[..count];
        let left_to_title = if has_title { 12. } else { 0. };
        let available = (free(hidden, inner, gap) - left_to_title).max(0.);
        let optical = available + gap / 2.;
        let min_gap = ((optical - title_floor - SEARCH_BASIS) / 2.).clamp(16., 28.);
        let text_room = optical - 2. * min_gap;
        let title_first = natural.min(NAME_FIRST).max(title_floor);
        let title_cap = if gap == large_gap {
            320.
        } else {
            NAME_CAP
        };
        // Width goes, in order, to: the buttons; the name's first 100
        // points (Search may be 90 here, without ⌘F); Search to 110 with
        // ⌘F; the name to 240; Search to 160; and, once the icon gaps are
        // at their widest, the name to 320.
        let (search_width, title_width) = if has_search {
            let search = (text_room - title_first).clamp(SEARCH_MIN, SEARCH_BASIS);
            let title = natural
                .min(NAME_CAP.max(title_floor))
                .min(text_room - search)
                .max(title_floor);
            let search = (text_room - title).clamp(search, SEARCH_CAP);
            let title = if gap == large_gap {
                natural
                    .min(320.)
                    .min(text_room - search)
                    .max(title)
            } else {
                title
            };
            (search, title)
        } else if has_title {
            (0., natural.min(title_cap).min(available))
        } else {
            (0., 0.)
        };
        let remaining = (available - title_width - search_width).max(0.);
        let between = (remaining / 2. + gap / 4.).min(remaining);
        OrdinaryBar {
            leading,
            trailing,
            gap,
            tail,
            hidden: hidden.to_vec(),
            before_zoom: 0.,
            zoom: 0.,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
            compact: false,
        }
    }

    #[test]
    fn search_narrows_to_ninety_before_the_name_drops_below_one_hundred() {
        load_fonts();
        let floor = floor(BarScale::Windowed);
        for name in [SHORT, LONG, "a.pdf"] {
            let natural = name_width(name, name_size(BarScale::Windowed))
                .ceil()
                .max(floor);
            let first = natural.min(NAME_FIRST);
            for width in 420..=1728 {
                let row = OrdinaryBar::fit(
                    width as f32,
                    false,
                    BarScale::Windowed,
                    natural,
                    floor,
                    &Layout::standard(),
                );
                if row.search_width == 0. {
                    continue;
                }
                assert!(row.search_width >= SEARCH_MIN, "{width}");
                // The name is short of its first 100 points only while Search is at 90.
                if row.title_width < first {
                    assert_eq!(row.search_width, SEARCH_MIN, "{name} at {width}");
                    assert!(row.title_width >= floor);
                }
                // Search is short of 110 (no ⌘F) only while the name keeps its first 100.
                if row.search_width < SEARCH_BASIS && row.search_width > SEARCH_MIN {
                    assert_eq!(row.title_width, first, "{name} at {width}");
                }
                // Search grows past 110 only once the name has 240 points, or all of it.
                if row.search_width > SEARCH_BASIS {
                    assert!(
                        row.title_width >= natural.min(NAME_CAP),
                        "{name} at {width}"
                    );
                }
                // The name is short of 240 only while Search is at most 110.
                if row.title_width < natural.min(NAME_CAP) {
                    assert!(row.search_width <= SEARCH_BASIS, "{name} at {width}");
                }
            }
        }
    }

    #[test]
    fn the_name_keeps_its_last_word_and_changes_in_one_place() {
        load_fonts();
        for (name, tail) in [
            ("Week 4 Field Guide.pdf", "Guide.pdf"),
            (SHORT, "survey.pdf"),
            (LONG, "Edition.pdf"),
            ("Scan_20261204_0001.pdf", "0001.pdf"),
            (
                "👩‍🏫é assignments from the spring semester.PDF",
                "semester.PDF",
            ),
        ] {
            for size in [12.5, 15.] {
                let mut previous = String::new();
                // Both the elision walk and the ink measurements are the
                // production ones. Cache repeated measurements in this sweep.
                let mut widths = std::collections::HashMap::new();
                for width in 20..=340 {
                    let shown = bar::fit_name(name, |candidate| {
                        *widths
                            .entry(candidate.to_owned())
                            .or_insert_with(|| name_width(candidate, size))
                            <= width as f32
                    });
                    assert!(
                        widths.get(&shown).is_none_or(|&ink| ink <= width as f32),
                        "{shown}"
                    );
                    if let (Some((head, end)), Some((old_head, old_end))) =
                        (shown.split_once('…'), previous.split_once('…'))
                    {
                        assert!(
                            head.starts_with(old_head) && end.ends_with(old_end),
                            "{previous} → {shown}"
                        );
                        if unicode_segmentation::UnicodeSegmentation::graphemes(head, true).count()
                            >= 2
                        {
                            assert_eq!(end, tail);
                        }
                        // Before the complete tail fits, only the initial
                        // grapheme can appear on the other side.
                        if !old_head.is_empty() && end != old_end {
                            assert_eq!(old_head, head);
                        }
                    }
                    previous = shown;
                }
            }
        }
        assert_eq!(fit_text("Week 4 Field Guide.pdf", 15., 89.), "W…uide.pdf");
        assert_eq!(fit_text("Week 4 Field Guide.pdf", 15., 98.), "W…Guide.pdf");
    }

    #[test]
    fn the_file_name_is_drawn_and_fitted_in_roboto_flex_semibold() {
        load_fonts();
        {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .unwrap();
            let db = system.raw().db();
            let query = cosmic_text::fontdb::Query {
                families: &[cosmic_text::fontdb::Family::Name("Roboto Flex")],
                weight: cosmic_text::fontdb::Weight(600),
                ..Default::default()
            };
            let face = db.face(db.query(&query).expect("semibold face")).unwrap();
            assert_eq!(face.weight, cosmic_text::fontdb::Weight(600));
        }
        let size = name_size(BarScale::Windowed);
        assert!(measure(SHORT, size, semibold()) > measure(SHORT, size, ui::font::TEXT) + 3.);
        let floor = floor(BarScale::Windowed);
        for name in [SHORT, LONG] {
            let natural = name_width(name, size).ceil().max(floor);
            for width in [613., 712., 900., 1512., 1728.] {
                let row = OrdinaryBar::fit(
                    width,
                    false,
                    BarScale::Windowed,
                    natural,
                    floor,
                    &Layout::standard(),
                );
                let shown = fit_text(name, size, row.title_width);
                assert!(
                    measure(&shown, size, semibold()) <= row.title_width,
                    "{name} at {width}"
                );
                assert!(shown.ends_with(".pdf"), "{shown}");
                if natural <= row.title_width {
                    assert_eq!(shown, name);
                } else {
                    assert!(shown.contains('…'));
                }
            }
        }
    }

    #[test]
    fn a_shortened_name_uses_the_ordinary_ellipsis_from_its_own_face() {
        use iced::advanced::text::{self, Paragraph as _};
        load_fonts();
        let size = name_size(BarScale::Windowed);
        let shown = fit_text("Week 4 Field Guide for the Spring Semester.pdf", size, 110.);
        assert!(
            shown.contains('\u{2026}') && !shown.contains("..."),
            "{shown}"
        );
        let paragraph = iced::advanced::graphics::text::Paragraph::with_text(text::Text {
            content: shown.as_str(),
            bounds: iced::Size::INFINITE,
            size: iced::Pixels(size),
            line_height: Default::default(),
            font: semibold(),
            align_x: Default::default(),
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        });
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        let db = system.raw().db();
        for run in paragraph.buffer().layout_runs() {
            for glyph in run.glyphs {
                let face = db.face(glyph.font_id).unwrap();
                assert_eq!(face.weight, cosmic_text::fontdb::Weight(600), "{shown}");
                assert!(face.families.iter().any(|(name, _)| name == "Roboto Flex"));
            }
        }
    }

    #[test]
    fn the_page_number_has_five_points_of_paper_on_each_side() {
        load_fonts();
        for scale in [BarScale::Standard, BarScale::Windowed] {
            let size = page_size(scale);
            let font = ui::font::TEXT;
            for number in ["1", "7", "12", "123", "4381", "iv", ""] {
                for after in ["of 12", "of 4381"] {
                    let space = 5.;
                    let line = PageLine::new("Page", number, after, scale);
                    let page_right = ink("Page", size, font).unwrap().1;
                    let number_x = measure("Page", size, font) + line.gap_before;
                    let (left, right) = ink(number, size, font).unwrap_or((0., 0.));
                    let of_left = line.after_x + ink(after, size, font).unwrap().0;
                    let before = number_x + left - page_right;
                    let behind = of_left - (number_x + right);
                    assert!(
                        (before - space).abs() < 0.01,
                        "{number:?} before {before} space {space}"
                    );
                    assert!(
                        (behind - space).abs() < 0.01,
                        "{number:?} after {behind} space {space}"
                    );
                    assert!(line.width >= line.after_x + measure(after, size, font) - 0.01);
                }
            }
        }
    }

    #[test]
    fn the_sidebar_ink_is_one_icon_gap_from_the_green_button() {
        for (width, gap) in [
            (613., 23.),
            (712., 23.),
            (900., 23.),
            (1200., 23.),
            (1500., 27.),
            (1512., 27.),
            (1728., 29.),
        ] {
            let row = OrdinaryBar::fit(
                width,
                false,
                BarScale::Windowed,
                144.,
                73.,
                &Layout::standard(),
            );
            assert_eq!(row.gap, gap);
            // Each button centres its ink in its own width plus one gap.
            assert_eq!(
                row.leading + row.gap / 2. - GREEN_BUTTON_EDGE,
                gap,
                "{width}"
            );
        }
        // Full screen has no window buttons and keeps its outer margin.
        assert_eq!(
            OrdinaryBar::fit(
                900.,
                true,
                BarScale::Windowed,
                144.,
                73.,
                &Layout::standard()
            )
            .leading,
            8.
        );
    }

    #[test]
    fn full_screen_pays_for_the_larger_controls_with_spacing() {
        load_fonts();
        let scale = BarScale::Windowed;
        let first = (900..1512)
            .find(|&w| fullscreen::spacing(w as f32, NAME_FIRST, scale, false).is_some())
            .unwrap();
        println!("First expanded width: {first}");
        #[cfg(target_os = "macos")]
        assert!(
            first <= 1168,
            "16-inch MacBook Pro Larger Text (1312 pt) and Largest Text (1168 pt) must get fullscreen tools; got first={first}"
        );
        assert!(
            fullscreen::spacing(960., NAME_FIRST, scale, false).is_none(),
            "narrow split-screen windows must fall back to the ordinary bar"
        );
        // The reader's 16-inch MacBook Pro (1312 pt logical) gets every fullscreen tool,
        // full untruncated document title, and full 160 pt Search pill.
        let guide_natural = name_width("Week 4 Field Guide.pdf", name_size(scale)).ceil();
        let at_1312 = fullscreen::spacing(1312., guide_natural, scale, false)
            .expect("1312 pt 16-inch MacBook Pro must show expanded fullscreen tools");
        assert_eq!(at_1312.title_width, guide_natural);
        assert!(at_1312.search_width >= SEARCH_CAP);
        assert!(at_1312.gap >= 18., "1312 pt gap={}", at_1312.gap);

        let textbook = "Biochemistry (Reginald H. Garrett, Charles M. Grisham).pdf";
        for name in [SHORT, LONG, textbook] {
            let natural = name_width(name, name_size(scale)).ceil();
            assert!(fullscreen::spacing((first - 1) as f32, natural, scale, false).is_none());
            let mut last = fullscreen::spacing(first as f32, natural, scale, false).unwrap();
            assert!((100. ..101.).contains(&last.title_width));
            // #259. Crossing a spacing tier used to take up to 100 pt away
            // from the title and make Search narrower as the bar grew.
            for width in first + 1..=2200 {
                let row = fullscreen::spacing(width as f32, natural, scale, false).unwrap();
                let at = format!("{width} {name}");
                assert!(row.title_width >= last.title_width - 0.001, "{at}");
                assert!(row.title_width <= natural.min(WIDE_NAME_CAP), "{at}");
                assert!(row.search_width >= last.search_width - 0.001, "{at}");
                assert!(row.search_width <= last.search_width + 1.001, "{at}");
                assert!(
                    (16. ..=34.).contains(&row.gap) && row.side + row.gap / 2. >= 22.,
                    "{at}"
                );
                assert!(
                    (SEARCH_CAP..=fullscreen::FULLSCREEN_SEARCH_MAX).contains(&row.search_width)
                );
                if row.title_width < natural.min(WIDE_NAME_CAP) - 0.01 {
                    assert!((row.search_width - SEARCH_CAP).abs() < 0.001, "{at}");
                    assert!((row.gap - 16.).abs() < 0.01, "{at}");
                }
                for full in [false, true] {
                    if width >= 1600 && name == textbook {
                        let fit = fullscreen::spacing(
                            width as f32 - fullscreen::native_inset(full),
                            natural,
                            scale,
                            false,
                        )
                        .unwrap();
                        assert_eq!(fit.title_width, natural, "{at} full {full}");
                        assert!(fit.search_width > SEARCH_CAP, "{at} full {full}");
                    }
                }
                last = row;
            }
            assert_eq!(last.title_width, natural.min(WIDE_NAME_CAP));
            assert_eq!(last.search_width, fullscreen::FULLSCREEN_SEARCH_MAX);
        }
        // At 1512 and 1728 pt, spare room beyond the clear space grows Search up to 320 pt,
        // and any room past 320 pt splits evenly onto both sides.
        let short_natural = name_width(SHORT, name_size(scale)).ceil();
        let at_1512 = fullscreen::spacing(1512., short_natural, scale, false).unwrap();
        let at_1728 = fullscreen::spacing(1728., short_natural, scale, false).unwrap();
        let at_2100 = fullscreen::spacing(2100., short_natural, scale, false).unwrap();
        assert!(at_1512.search_width > SEARCH_CAP);
        assert!(at_1728.search_width >= at_1512.search_width);
        assert!(at_1728.search_width <= fullscreen::FULLSCREEN_SEARCH_MAX);
        assert_eq!(at_2100.search_width, fullscreen::FULLSCREEN_SEARCH_MAX);
        assert!(at_2100.side + at_2100.gap / 2. > 65.);
    }

    /// The reader (8 Dec): "why the heck is the title not centered here?", "so much
    /// white space on the left of the title compared to no space between it
    /// and search" and "there is not equal space between title search and
    /// the tools". In full screen the clear space from the middle tools to the
    /// name, from the name to Search, and from Search to the right-hand tools
    /// is equal, ink to ink, at every width and name length, Laser on or off.
    #[test]
    fn full_screen_spaces_the_name_and_search_evenly() {
        load_fonts();
        let scale = BarScale::Windowed;
        for width in [1312., 1512., 1728., 1920., 2560.] {
            for name in [SHORT, "Week 4 Field Guide.pdf", LONG] {
                let natural = name_width(name, name_size(scale)).ceil().max(floor(scale));
                for laser in [false, true] {
                    let mut layout = customize::FullLayout::standard();
                    let keep: &[Item] = if laser { &[Item::Laser] } else { &[] };
                    if laser {
                        fullscreen::insert_right_before_mark_up(&mut layout, Item::Laser);
                    }
                    let fit =
                        fullscreen::fit_layout(width, name, natural, scale, &layout, keep).unwrap();
                    let zones = fullscreen::place_full_zones(&fit, &layout, scale);
                    let at = format!("{width} {name} laser {laser}");
                    // Placed tools carry half a gap of margin beside their ink.
                    let middle_ink = zones.middle.last().map(|p| p.start + p.width).unwrap()
                        - fit.gap / 2.;
                    let left = zones.name_start - middle_ink;
                    let size = name_size(scale);
                    // A shortened name's ink ends before its box does.
                    let ink = if natural > fit.title_width {
                        name_width(&fit_text(name, size, fit.title_width), size)
                    } else {
                        fit.title_width
                    };
                    let between = zones.search_start - zones.name_start - ink;
                    let right =
                        zones.right_start + fit.gap / 2. - (zones.search_start + fit.search_width);
                    assert!((left - between).abs() < 0.01, "{at}: {left} vs {between}");
                    assert!((right - between).abs() < 0.01, "{at}: {right} vs {between}");
                    assert!(between >= NAME_SPACE, "{at}: {between}");
                }
            }
        }
    }

    #[test]
    fn full_screen_keeps_the_name_beside_search_and_the_active_laser_on_the_right() {
        load_fonts();
        let scale = BarScale::Windowed;
        for width in [1312., 1512., 1728.] {
            for name in [SHORT, "Week 4 Field Guide.pdf", LONG] {
                let natural = name_width(name, name_size(scale)).ceil().max(floor(scale));
                for laser in [false, true] {
                    let mut layout = customize::FullLayout::standard();
                    let keep: &[Item] = if laser { &[Item::Laser] } else { &[] };
                    if laser {
                        fullscreen::insert_right_before_mark_up(&mut layout, Item::Laser);
                    }
                    let fit =
                        fullscreen::fit_layout(width, name, natural, scale, &layout, keep).unwrap();
                    let zones = fullscreen::place_full_zones(&fit, &layout, scale);
                    let at = format!("{width} {name} laser {laser}");
                    assert!(
                        (zones.search_start - zones.name_start - fit.title_width - fit.name_space)
                            .abs()
                            < 0.01,
                        "{at}"
                    );
                    let controls = zones.middle.last().map(|p| p.start + p.width).unwrap();
                    assert!(zones.name_start - controls >= 14., "{at}: {controls}");
                    assert!(
                        (zones.search_start + fit.search_width + fit.trail() - zones.right_start)
                            .abs()
                            < 0.01,
                        "{at}"
                    );
                    // The row still ends exactly at the window's right edge.
                    let end = zones.right.last().map(|p| p.start + p.width).unwrap()
                        + Glyph::More.width_at(scale)
                        + fit.gap;
                    assert!(
                        end <= width - 4. + 0.01 && end >= width - 40.,
                        "{at}: {end}"
                    );
                    if laser {
                        assert!(zones.middle.iter().all(|p| p.item != Item::Laser), "{at}");
                        let items: Vec<_> = zones.right.iter().map(|p| p.item).collect();
                        let pen = items.iter().position(|&i| i == Item::MarkUp).unwrap();
                        assert_eq!(items[pen - 1], Item::Laser, "{at}: {items:?}");
                    } else {
                        assert!(fit.hidden.is_empty(), "{at}: {:?}", fit.hidden);
                    }
                }
            }
        }
    }

    #[test]
    fn the_gap_ramp_then_the_two_heading_limits_control_width_allocation() {
        load_fonts();
        let scale = BarScale::Standard;
        let floor = floor(scale);
        let short = name_width(SHORT, name_size(scale)).ceil();
        let long = name_width(LONG, name_size(scale)).ceil();
        for (width, gap, short_title, short_search, long_title, long_search) in [
            (613., 17., 80., 90., 80., 90.),
            (712., 17., short, 119., 117., 110.),
            (800., 17., short, 160., 205., 110.),
            (900., 17., short, 160., 255., 160.),
            (1200., 17., short, 160., 520., 160.),
            (1512., 21., short, 160., 520., 160.),
            (1728., 23., short, 160., 520., 160.),
        ] {
            for (natural, title, search) in [
                (short, short_title, short_search),
                (long, long_title, long_search),
            ] {
                let row =
                    OrdinaryBar::fit(width, false, scale, natural, floor, &Layout::standard());
                assert_eq!(row.gap, gap);
                assert!(
                    (row.title_width - title).abs() <= 5. && (row.search_width - search).abs() <= 5.,
                    "width {width}: got ({}, {}), expected ({title}, {search})",
                    row.title_width,
                    row.search_width
                );
                assert_even(&row, &format!("{width}"));
            }
        }
    }

    #[test]
    fn enlarged_window_contents_keep_the_width_priorities() {
        load_fonts();
        let scale = BarScale::Windowed;
        let floor = floor(scale);
        let short = name_width(SHORT, name_size(scale)).ceil();
        assert_eq!((name_size(scale), page_size(scale)), (15., 12.5));
        // The reader's 889-point window (with AppKit unified toolbar button reserve):
        // the long name has 181 points and Search 110.
        for (width, gap, short_title, short_search, long_title, long_search, hidden) in [
            (613., 23., 89., 90., 89., 90., 4),
            (712., 23., 89., 90., 89., 90., 1),
            (800., 23., 100., 102., 100., 102., 0),
            (889., 23., short, 160., 181., 110., 0),
            (900., 23., short, 160., 192., 110., 0),
            (1200., 23., short, 160., 442., 160., 0),
            (1512., 27., short, 160., 520., 160., 0),
            (1728., 29., short, 160., 520., 160., 0),
        ] {
            for (name, title, search) in [
                (SHORT, short_title, short_search),
                (LONG, long_title, long_search),
            ] {
                let natural = name_width(name, name_size(scale)).ceil().max(floor);
                let row =
                    OrdinaryBar::fit(width, false, scale, natural, floor, &Layout::standard());
                println!(
                    "{width} {name}: title {} search {} gap {} hidden {:?}",
                    row.title_width, row.search_width, row.gap, row.hidden
                );
                assert_eq!(row.gap, gap, "{width} {name}");
                assert!(
                    (row.title_width - title).abs() <= 5.
                        && (row.search_width - search).abs() <= 5.,
                    "{width} {name}: got ({}, {}), expected ({title}, {search})",
                    row.title_width,
                    row.search_width
                );
                assert_eq!(
                    row.hidden.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
                    &HIDE_FIRST[1..1 + hidden]
                );
                assert_even(&row, &format!("{width} {name}"));
            }
        }
    }
}
