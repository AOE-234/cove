//! Expanded PDF controls use the reading column's usable width in either window mode.
use super::customize::{FullLayout, HIDE_ORDER, Item, Placement, TargetBar, Zone};
use super::*;
use crate::pdf::viewer::ReadingPointer;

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

/// Keep the native controls and eight points to their right clear of all
/// button hit areas. The regular outside padding already supplies four.
pub(super) fn native_inset(fullscreen: bool) -> f32 {
    if fullscreen {
        0.
    } else {
        GREEN_BUTTON_EDGE + 8. - OUTER_PAD
    }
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

#[cfg(test)]
pub(super) struct Spacing {
    pub title_width: f32,
    pub gap: f32,
    pub side: f32,
    pub search_width: f32,
}

pub(super) struct FullFit {
    pub inset: f32,
    pub title_width: f32,
    pub gap: f32,
    pub side: f32,
    pub search_width: f32,
    pub hidden: Vec<Item>,
    /// How far the file name, with Search beside it, moves right (or left
    /// when negative) from where the tools would leave it, so the spaces
    /// around the name and Search are equal.
    pub name_shift: f32,
    /// Clear space between the name and Search.
    pub name_space: f32,
}

impl FullFit {
    /// The first icon keeps one ordinary gap from the green button. Share
    /// any extra inset across the three flexible spaces via `even`.
    pub fn in_window(mut self, fullscreen: bool) -> Self {
        if !fullscreen {
            let extra = ((self.gap - GAP_MIN) / 2.).max(0.);
            self.inset = native_inset(false) + extra;
            self.side -= extra / 2.;
        }
        self
    }

    /// The spaces made equal for the heading's real ink (`(left, right)` in
    /// its box, both lines).
    pub fn even(mut self, ink: (f32, f32)) -> Self {
        let slack = self.title_width - ink.1;
        let (name_shift, name_space) = equal_gaps(self.gap, self.side, ink.0, slack);
        self.name_shift = name_shift;
        self.name_space = name_space;
        self
    }

    /// Room left of the name, after the middle tools.
    pub fn lead(&self) -> f32 {
        name_lead(self.gap, self.side) + self.name_shift
    }

    /// Room right of Search, before the right-hand tools.
    pub fn trail(&self) -> f32 {
        self.side - self.name_shift - (self.name_space - NAME_SPACE)
    }
}

pub(super) struct FullZones {
    pub left: Vec<Placement>,
    pub middle: Vec<Placement>,
    pub right: Vec<Placement>,
    pub left_start: f32,
    pub middle_start: f32,
    pub right_start: f32,
    /// Where the file name's box and Search start.
    #[cfg(test)]
    pub name_start: f32,
    #[cfg(test)]
    pub search_start: f32,
}

/// Room between the middle controls and the file name. The name sits
/// `NAME_SPACE` before Search, as in the ordinary window; with this room
/// Search and the right controls keep the places the spacing gives them.
fn name_lead(gap: f32, side: f32) -> f32 {
    gap + side - NAME_SPACE
}

/// The reader (8 Dec): the clear space from the middle tools to the name, from the
/// name to Search, and from Search to the right-hand tools is equal, ink to
/// ink. The three spaces share the room the spacing leaves; Search keeps its
/// width. `bearing` is the name's box left of its ink and `slack` the part
/// right of it (both lines, a shortened name's real ink). Tools count their
/// symbols, so nothing moves when a tool turns on. Returns how far the name
/// moves and the box-to-Search space.
fn equal_gaps(gap: f32, side: f32, bearing: f32, slack: f32) -> (f32, f32) {
    // Each placed tool carries half a gap of margin beside its ink.
    let lead = name_lead(gap, side);
    let before = gap / 2. + lead + bearing;
    let room = before + NAME_SPACE + slack + (side + gap / 2.);
    let each = room / 3.;
    (each - before, each - slack)
}

/// Box width left unused by the name as drawn (a shortened name ends before
/// its box does).
fn name_slack(name: &str, natural: f32, title_width: f32, scale: BarScale) -> f32 {
    if natural <= title_width || name.is_empty() {
        return 0.;
    }
    let size = name_size(scale);
    (title_width - name_width(&fit_text(name, size, title_width), size)).max(0.)
}

/// Computes spacing for a fixed visible set of tools on the wide full-screen bar.
fn spacing_for_layout(
    width: f32,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    hidden: &[Item],
) -> Option<(f32, f32, f32, f32)> {
    spacing_with_search(width, natural, scale, layout, hidden, SEARCH_CAP)
}

/// Preserve the minimum Search field and all visible controls. The title
/// grows to its natural width before Search and the spaces grow together.
fn spacing_with_search(
    width: f32,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    hidden: &[Item],
    pill: f32,
) -> Option<(f32, f32, f32, f32)> {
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
    // floor, traffic lights and More hit area. The tail consumes one gap.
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
    Some((title_width, gap, clear - gap / 2., pill + growth))
}

// Match the ordinary bar's contiguous 54-point More target even when the
// compact icon gaps would make the last control narrower than its peers.
fn more_tail(scale: BarScale, gap: f32) -> f32 {
    // An additional Retina pixel keeps both fractional boundaries from
    // falling just inside an integral pointer coordinate.
    (scale.points(component::TOOL_WIDTH) + 0.5 - Glyph::More.width_at(scale) - gap).max(0.)
}

/// Wish #188: while a search is typed, Search widens to `pill` (room for
/// the word with its arrows and Clear) when the same tools still fit, the
/// gaps giving way before the name. It never sends another tool to `…`, so
/// the bar does not rearrange under the keyboard.
fn widen_for_search(
    fit: FullFit,
    width: f32,
    name: &str,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    pill: f32,
) -> FullFit {
    if fit.search_width >= pill {
        return fit;
    }
    let widened = spacing_with_search(width, natural, scale, layout, &fit.hidden, pill);
    match widened {
        Some((title_width, gap, side, search_width)) => {
            let (name_shift, name_space) =
                equal_gaps(gap, side, 0., name_slack(name, natural, title_width, scale));
            FullFit {
                name_shift,
                name_space,
                title_width,
                gap,
                side,
                search_width,
                ..fit
            }
        }
        None => fit,
    }
}

/// Whether `width` is wide enough for the wide full-screen bar (threshold is
/// anchored to `FullLayout::standard()` with no temporary Laser so adding tools
/// overflows into `…` rather than swapping back to the ordinary narrow bar).
pub(super) fn can_expand(width: f32, natural: f32, scale: BarScale) -> bool {
    spacing_for_layout(width, natural, scale, &FullLayout::standard(), &[]).is_some()
}

/// Fits a customizable `FullLayout` into the wide full-screen bar.
/// Falls back (`None`) only below `can_expand`; above that threshold, overflow
/// items hide one by one in `HIDE_ORDER` (skipping `keep_visible`) into `…`.
pub(super) fn fit_layout(
    width: f32,
    name: &str,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    keep_visible: &[Item],
) -> Option<FullFit> {
    if !can_expand(width, natural, scale) {
        return None;
    }
    let mut hidden = Vec::new();
    if let Some((title_width, gap, side, search_width)) =
        spacing_for_layout(width, natural, scale, layout, &hidden)
    {
        let (name_shift, name_space) =
            equal_gaps(gap, side, 0., name_slack(name, natural, title_width, scale));
        return Some(FullFit {
            inset: 0.,
            name_shift,
            name_space,
            title_width,
            gap,
            side,
            search_width,
            hidden,
        });
    }
    for item in layout
        .tools()
        .filter(|i| matches!(i, Item::Markup(_)))
        .chain(HIDE_ORDER)
    {
        if layout.location(item).is_some() && !keep_visible.contains(&item) {
            hidden.push(item);
            if let Some((title_width, gap, side, search_width)) =
                spacing_for_layout(width, natural, scale, layout, &hidden)
            {
                let (name_shift, name_space) =
                    equal_gaps(gap, side, 0., name_slack(name, natural, title_width, scale));
                return Some(FullFit {
                    inset: 0.,
                    name_shift,
                    name_space,
                    title_width,
                    gap,
                    side,
                    search_width,
                    hidden,
                });
            }
        }
    }
    // Extreme fallback: hide kept items too only if compact still cannot fit.
    for &item in &HIDE_ORDER {
        if layout.location(item).is_some() && !hidden.contains(&item) {
            hidden.push(item);
            if let Some((title_width, gap, side, search_width)) =
                spacing_for_layout(width, natural, scale, layout, &hidden)
            {
                let (name_shift, name_space) =
                    equal_gaps(gap, side, 0., name_slack(name, natural, title_width, scale));
                return Some(FullFit {
                    inset: 0.,
                    name_shift,
                    name_space,
                    title_width,
                    gap,
                    side,
                    search_width,
                    hidden,
                });
            }
        }
    }
    None
}

/// Compatibility helper for layout tests exercising standard full-screen spacing.
#[cfg(test)]
pub(super) fn spacing(
    width: f32,
    natural: f32,
    scale: BarScale,
    laser_active: bool,
) -> Option<Spacing> {
    let standard = FullLayout::standard();
    if laser_active {
        let mut with_laser = standard.clone();
        insert_right_before_mark_up(&mut with_laser, Item::Laser);
        if let Some((title_width, gap, side, search_width)) =
            spacing_for_layout(width, natural, scale, &with_laser, &[])
        {
            return Some(Spacing {
                title_width,
                gap,
                side,
                search_width,
            });
        }
    }
    spacing_for_layout(width, natural, scale, &standard, &[]).map(
        |(title_width, gap, side, search_width)| Spacing {
            title_width,
            gap,
            side,
            search_width,
        },
    )
}

fn insert_middle_before_undo(layout: &mut FullLayout, item: Item) {
    let pos = layout
        .middle
        .iter()
        .position(|&i| i == Item::Undo)
        .unwrap_or(layout.middle.len());
    layout.middle.insert(pos, item);
}

/// Where an active, unpinned Laser appears: on the right just before Mark up,
/// as in the ordinary window.
pub(super) fn insert_right_before_mark_up(layout: &mut FullLayout, item: Item) {
    let pos = layout
        .right
        .iter()
        .position(|&i| i == Item::MarkUp)
        .unwrap_or(layout.right.len());
    layout.right.insert(pos, item);
}

pub(super) fn place_full_zones(fit: &FullFit, layout: &FullLayout, scale: BarScale) -> FullZones {
    let place = |zone: Zone, x: &mut f32| {
        layout
            .zone(zone)
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, item)| !fit.hidden.contains(item))
            .map(|(index, item)| {
                let width = item.width_at(scale) + fit.gap;
                let placement = Placement {
                    item,
                    index,
                    start: *x,
                    width,
                };
                *x += width;
                placement
            })
            .collect()
    };
    let mut x = OUTER_PAD + fit.inset;
    let left_start = x;
    let left = place(Zone::Left, &mut x);
    x += fit.gap / 2.;
    x += 2. * BOX_INSET + 2. * choice_width(LAYOUT, scale);
    x += fit.gap;
    x += 2. * BOX_INSET + 2. * choice_width(POINTER, scale);
    x += fit.gap / 2.;
    let middle_start = x;
    let middle = place(Zone::Middle, &mut x);
    x += fit.lead();
    #[cfg(test)]
    let name_start = x;
    x += fit.title_width;
    x += fit.name_space;
    #[cfg(test)]
    let search_start = x;
    x += fit.search_width;
    x += fit.trail();
    let right_start = x;
    let right = place(Zone::Right, &mut x);
    FullZones {
        left,
        middle,
        right,
        left_start,
        middle_start,
        right_start,
        #[cfg(test)]
        name_start,
        #[cfg(test)]
        search_start,
    }
}

impl PdfWindow {
    pub(super) fn full_screen_bar_effective(
        &self,
        viewer: &PdfViewer,
        customizing: bool,
        width: f32,
    ) -> (FullLayout, Vec<Item>) {
        if customizing {
            return (self.full_screen_bar.clone(), Vec::new());
        }
        let need_temp_laser = self.laser.active
            && self.full_screen_bar.location(Item::Laser).is_none()
            && !self.visible_on_strip(Item::Laser.on_strip(), width);
        let need_temp_note = viewer.edit.tool == crate::pdf::markup::Tool::Note
            && !self.markup_bar
            && self.full_screen_bar.location(Item::AddNote).is_none();
        let mut tmp = self.full_screen_bar.clone();
        let mut keep_visible = Vec::new();
        if need_temp_note {
            insert_middle_before_undo(&mut tmp, Item::AddNote);
        }
        if viewer.edit.tool == crate::pdf::markup::Tool::Note {
            keep_visible.push(Item::AddNote);
        }
        if need_temp_laser {
            insert_right_before_mark_up(&mut tmp, Item::Laser);
        }
        if self.laser.active {
            keep_visible.push(Item::Laser);
        }
        if self.active_split().is_some() {
            if tmp.location(Item::Split).is_none() {
                tmp.left.insert(0, Item::Split);
            }
            keep_visible.push(Item::Split);
        }
        (tmp, keep_visible)
    }

    pub(super) fn expanded_bar<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        name: &str,
        page: &str,
        natural: f32,
    ) -> Option<Element<'a, Message>> {
        let scale = self.bar_scale();
        let arranged = self
            .customizing
            .as_ref()
            .filter(|state| state.target == TargetBar::FullScreen);
        let (bar_layout, keep_visible) =
            self.full_screen_bar_effective(viewer, arranged.is_some(), width);
        let inset = native_inset(self.fullscreen);
        let width = width - inset;
        let fit = fit_layout(width, name, natural, scale, &bar_layout, &keep_visible)?;
        let fit = if viewer.search.query.is_empty() || arranged.is_some() {
            fit
        } else {
            let pill = SearchSizes::searching(scale).cap;
            widen_for_search(fit, width, name, natural, scale, &bar_layout, pill)
        };
        let heading = self.heading_ink(viewer, name, page, fit.title_width);
        let fit = fit
            .in_window(self.fullscreen)
            .even((heading.left, heading.right));
        let inset = fit.inset;
        let zones = place_full_zones(&fit, &bar_layout, scale);
        let (lead, name_space, trail) = (fit.lead(), fit.name_space, fit.trail());
        let FullFit {
            title_width,
            gap,
            search_width,
            hidden,
            ..
        } = fit;
        if viewer.reading_pointer.get() == ReadingPointer::Hidden {
            viewer.reading_pointer.set(ReadingPointer::Select);
        }
        let render_zone = |placed: Vec<Placement>| {
            iced::widget::opaque(
                iced::widget::Row::with_children(
                    placed
                        .into_iter()
                        .map(|placement| self.placed_tool(viewer, placement, arranged, gap)),
                )
                .align_y(Center),
            )
        };
        let inert = arranged.is_some();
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
        let tail = more_tail(scale, gap);
        let more = if inert {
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
                        FullLayout::standard()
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
                                | Item::Laser
                                | Item::AddNote
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.more_button(viewer, missing, gap, tail, true)
        };
        let row = iced::widget::row![
            render_zone(zones.left),
            space().width(gap / 2.),
            choices(LAYOUT),
            space().width(gap),
            choices(POINTER),
            space().width(gap / 2.),
            render_zone(zones.middle),
            space().width(lead),
            self.reading_heading(viewer, name, page, title_width, inert),
            space().width(name_space),
            iced::widget::opaque(self.reading_search(
                viewer,
                search_width,
                true,
                inert,
                super::StatusAttach::Below,
            )),
            space().width(trail),
            render_zone(zones.right),
            more
        ]
        .align_y(Center);
        let controls = container(row)
            .padding(
                iced::Padding::default()
                    .left(inset + OUTER_PAD)
                    .right(OUTER_PAD),
            )
            .height(Fill)
            .align_y(Center);
        Some(iced::widget::stack![self.reading_title_surface(), controls].into())
    }
}
