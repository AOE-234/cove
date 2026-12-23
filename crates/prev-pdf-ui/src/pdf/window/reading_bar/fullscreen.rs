//! Expanded PDF controls use the reading column's usable width in either window mode.
use super::customize::{BarLayout, FullLayout, Item};
use super::*;

/// Inset matching the segmented pill's 1-point outline so selected and
/// hovered halves fill the pill completely edge to edge.
const BOX_INSET: f32 = 1.;
const CHOICE_PADDING: f32 = 12.;
const OUTER_PAD: f32 = 4.;
const LAYOUT: [Glyph; 2] = [Glyph::OneColumn, Glyph::TwoPages];
const POINTER: [Glyph; 2] = [Glyph::Select, Glyph::Hand];

const GAP_MIN: f32 = 16.;
const GAP_MAX: f32 = 34.;
const SEARCH_CLEAR_MIN: f32 = 25.;
const SEARCH_CLEAR_MAX: f32 = 65.;
pub(super) const FULLSCREEN_SEARCH_MAX: f32 = 320.;

/// What the bar's start takes beyond its outside padding, at the narrowest
/// gap. In a window the first tool stands one gap from the Menu button, as
/// far as the others from each other; in full screen its symbol starts where
/// every format's does.
pub(super) fn native_inset(fullscreen: bool) -> f32 {
    let ink = if fullscreen {
        bar::document::first_ink()
    } else {
        crate::title_bar::buttons_ink() + GAP_MIN
    };
    ink - GAP_MIN / 2. - OUTER_PAD
}

fn choice_width(icons: [Glyph; 2], scale: BarScale) -> f32 {
    let [first, second] = icons;
    // Keep the page layout pill's hit area and Search allocation when the
    // narrower live Two Pages symbol replaces the original pair of outlines.
    let minimum = match (icons == LAYOUT, scale) {
        (true, BarScale::Standard) => 26.,
        (true, BarScale::Windowed) => 35.,
        (false, _) => 0.,
    };
    first
        .width_at(scale)
        .max(second.width_at(scale))
        .max(minimum)
        + scale.points(CHOICE_PADDING)
}

pub(super) struct Spacing {
    pub title_width: f32,
    pub gap: f32,
    pub side: f32,
    pub search_width: f32,
}

/// Preserve the minimum Search field and all visible controls. The title
/// grows to its natural width before Search and the spaces grow together.
fn spacing_with_search<const WIDE: bool>(
    width: f32,
    natural: f32,
    scale: BarScale,
    layout: &BarLayout<WIDE>,
    hidden: &[Item],
    pill: f32,
) -> Option<Spacing> {
    debug_assert_eq!(
        Glyph::Bookmark.width_at(scale),
        Glyph::Bookmarked.width_at(scale)
    );
    let boxes = 4. * BOX_INSET + 2. * (choice_width(LAYOUT, scale) + choice_width(POINTER, scale));
    let mut visible_count = 0_usize;
    let mut ink = Glyph::More.width_at(scale);
    for item in layout.tools() {
        if !hidden.contains(&item) {
            visible_count += 1;
            ink += item.width_at(scale);
        }
    }
    // Four points at each outer edge. Every free button contributes one
    // gap across its two hit-area margins. Complete the two margins beside
    // the boxes, put one full gap between the boxes, and keep one for the
    // room before the heading.
    let base_fixed = 2. * OUTER_PAD + ink + boxes;
    let gaps = visible_count as f32 + 3.;
    let budget = |gap| gaps * gap + 2. * SEARCH_CLEAR_MIN + more_tail(scale, gap);
    let floor = natural.min(NAME_FIRST);
    let idle_room = width - base_fixed - budget(GAP_MIN) - floor;
    if idle_room < SEARCH_CAP {
        return None;
    }
    // At the first expanded widths a typed query needs a little more
    // room. Narrow only the icon gaps, keeping the same tools, the title
    // floor, Menu button and More hit area. The tail consumes one gap.
    let compact = GAP_MIN - ((pill - idle_room) / (gaps - 1.)).clamp(0., 4.);
    let minimum = budget(compact);
    let room = width - base_fixed - minimum;
    // Even if the entire ideal active field cannot fit, use all available
    // space for the count and step arrows before dropping any of them.
    let pill = pill.min(room - floor);
    let title_width = natural.min(WIDE_NAME_CAP).min(room - pill);
    let extra = (room - title_width - pill).max(0.);

    // Share spare points continuously. Switching spacing tiers used to
    // shrink the name by up to a hundred points as the window got wider.
    let search_growth = (FULLSCREEN_SEARCH_MAX - pill).max(0.);
    let span =
        budget(GAP_MAX) + 2. * (SEARCH_CLEAR_MAX - SEARCH_CLEAR_MIN) - minimum + search_growth;
    let fraction = (extra / span).min(1.);
    let gap = compact + fraction * (GAP_MAX - compact);
    let growth = fraction * search_growth;
    let clear = (minimum + extra - growth - gaps * gap - more_tail(scale, gap)) / 2.;
    Some(Spacing {
        title_width,
        gap,
        side: clear - gap / 2.,
        search_width: pill + growth,
    })
}

// Match the ordinary bar's contiguous 54-point More target even when the
// compact icon gaps would make the last control narrower than its peers.
fn more_tail(scale: BarScale, gap: f32) -> f32 {
    // Half a point more keeps both fractional boundaries from falling just
    // inside an integral pointer coordinate.
    (scale.points(component::TOOL_WIDTH) + 0.5 - Glyph::More.width_at(scale) - gap).max(0.)
}

/// Anchor the breakpoint to the standard tools, independent of temporary
/// tools and the user's saved toolbar.
pub(super) fn can_expand(width: f32, natural: f32, scale: BarScale) -> bool {
    spacing_with_search(
        width,
        natural,
        scale,
        &FullLayout::standard(),
        &[],
        SEARCH_CAP,
    )
    .is_some()
}

impl OrdinaryBar {
    /// The expanded row pays for the permanent selector pairs. The same
    /// layout is used for a wide window and a full-screen reading column.
    pub(super) fn expanded<const WIDE: bool>(
        room: BarRoom,
        layout: &BarLayout<WIDE>,
        keep: &[Item],
        searching: Option<SearchSizes>,
        ink: impl FnOnce(f32) -> (f32, f32),
    ) -> Option<Self> {
        let BarRoom {
            width,
            fullscreen,
            natural,
            scale,
            ..
        } = room;
        let native_inset = native_inset(fullscreen);
        let spacing = |hidden: &[Item], pill| {
            spacing_with_search(width - native_inset, natural, scale, layout, hidden, pill)
        };
        let mut hidden = Vec::new();
        let mut fit = spacing(&hidden, SEARCH_CAP);
        if fit.is_none() {
            for item in layout.hide_order(keep) {
                hidden.push(item);
                fit = spacing(&hidden, SEARCH_CAP);
                if fit.is_some() {
                    break;
                }
            }
        }
        let mut fit = fit?;
        // A typed search may narrow the icon gaps, never hide another tool.
        if let Some(sizes) = searching
            && sizes.cap > fit.search_width
        {
            fit = spacing(&hidden, sizes.cap).unwrap_or(fit);
        }
        let Spacing {
            title_width,
            gap,
            mut side,
            search_width,
        } = fit;
        let extra = if fullscreen {
            (GAP_MIN - gap) / 2.
        } else {
            ((gap - GAP_MIN) / 2.).max(0.)
        };
        side -= extra / 2.;
        // Equalize the three clear spaces using the actual ink of both lines.
        let (bearing, right) = ink(title_width);
        let slack = title_width - right;
        let lead = gap + side - NAME_SPACE;
        let before = gap / 2. + lead + bearing;
        let each = (before + NAME_SPACE + slack + (side + gap / 2.)) / 3.;
        let shift = each - before;
        let between = each - slack;
        let after_search = side - shift - (between - NAME_SPACE);
        Some(Self {
            leading: OUTER_PAD + (native_inset + extra),
            trailing: OUTER_PAD,
            gap,
            tail: more_tail(scale, gap),
            hidden,
            zoom: 0.,
            before_zoom: 0.,
            left_to_title: lead + shift,
            title_width,
            search_width,
            between,
            remaining: between + after_search,
            after_search,
            compact: false,
        })
    }
}

#[cfg(test)]
pub(super) fn fit_layout(
    width: f32,
    name: &str,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    keep: &[Item],
) -> Option<OrdinaryBar> {
    let room = BarRoom::new(width, true, scale, natural, 0.);
    if !room.can_expand() {
        return None;
    }
    OrdinaryBar::expanded(room, layout, keep, None, |title| {
        let size = name_size(scale);
        let right = if natural > title && !name.is_empty() {
            name_width(&fit_text(name, size, title), size).min(title)
        } else {
            title
        };
        (0., right)
    })
}

/// Compatibility helper for layout tests exercising standard full-screen spacing.
#[cfg(test)]
pub(super) fn spacing(
    width: f32,
    natural: f32,
    scale: BarScale,
    laser_active: bool,
) -> Option<Spacing> {
    let mut layout = FullLayout::standard();
    let fit =
        |layout: &FullLayout| spacing_with_search(width, natural, scale, layout, &[], SEARCH_CAP);
    let standard = fit(&layout);
    if !laser_active {
        return standard;
    }
    insert_right_before_mark_up(&mut layout, Item::Laser);
    fit(&layout).or(standard)
}

/// Where an active, unpinned Laser appears: on the right just before Mark up,
/// as in the ordinary window.
pub(super) fn insert_right_before_mark_up<const WIDE: bool>(
    layout: &mut BarLayout<WIDE>,
    item: Item,
) {
    let pos = layout
        .right
        .iter()
        .position(|&i| i == Item::MarkUp)
        .unwrap_or(layout.right.len());
    layout.right.insert(pos, item);
}

pub(super) fn advance_choices(x: &mut f32, gap: f32, scale: BarScale) {
    *x += gap / 2.;
    *x += 2. * BOX_INSET + 2. * choice_width(LAYOUT, scale);
    *x += gap;
    *x += 2. * BOX_INSET + 2. * choice_width(POINTER, scale);
    *x += gap / 2.;
}

impl PdfWindow {
    pub(super) fn add_choices<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        row: iced::widget::Row<'a, Message>,
        gap: f32,
        inert: bool,
    ) -> iced::widget::Row<'a, Message> {
        let scale = self.bar_scale();
        let choices = |icons: [Glyph; 2]| {
            let width = choice_width(icons, scale);
            let row = iced::widget::Row::with_children(icons.into_iter().map(|g| {
                let active = Self::reading_active(viewer, g);
                if inert {
                    bar::inert_boxed_glyph(g, active, width, scale)
                } else {
                    bar::boxed_glyph(g, tip(g), self.bar_message(viewer, g), active, width, scale)
                }
            }))
            .align_y(Center);
            container(row)
                .padding(BOX_INSET)
                .height(scale.points(28.))
                .align_y(Center)
                .style(move |theme| {
                    container::Style::default()
                        .background(bar::field(theme))
                        .border(
                            iced::border::rounded(scale.points(8.))
                                .width(1)
                                .color(bar::hairline(theme)),
                        )
                })
        };
        row.push(space().width(gap / 2.))
            .push(choices(LAYOUT))
            .push(space().width(gap))
            .push(choices(POINTER))
            .push(space().width(gap / 2.))
    }
}
