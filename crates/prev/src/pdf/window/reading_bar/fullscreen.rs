//! Expanded controls for a full-screen PDF, using the actual reading column width.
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

/// The narrowest and widest even gap in the spacious full-screen tier, ink to ink.
const GAPS: std::ops::RangeInclusive<u8> = 28..=34;
/// Narrowest compact full-screen gap for Larger Text MacBook displays (e.g. 16-inch at 1312 pt).
const COMPACT_GAP_MIN: f32 = 16.;
/// Narrowest clear space on each side of Search in the compact full-screen tier.
const COMPACT_SEARCH_CLEAR_MIN: f32 = 22.;
/// Search's clear space on each side, ink to ink, at the least in the spacious tier.
const SEARCH_CLEAR: f32 = 65.;
/// Full-screen Search expands up to this width before adding extra side margin.
pub(super) const FULLSCREEN_SEARCH_MAX: f32 = 320.;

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
    #[allow(dead_code)]
    pub include_laser: bool,
}

pub(super) struct FullFit {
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

/// The clear space from the middle tools to the name, from the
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
    spacing_with_search(width, natural, scale, layout, hidden, SEARCH_CAP, 0.)
}

/// As [`spacing_for_layout`], with Search at least `pill` wide and, when
/// the spacious tier would shorten the name below `keep_title`, the
/// compact tier's narrower gaps instead.
fn spacing_with_search(
    width: f32,
    natural: f32,
    scale: BarScale,
    layout: &FullLayout,
    hidden: &[Item],
    pill: f32,
    keep_title: f32,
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
            ink += item.glyph().width_at(scale);
        }
    }
    // Four points at each outer edge. Every free button contributes one
    // gap across its two hit-area margins. Complete the two margins beside
    // the boxes, put one full gap between the boxes, and keep one for the
    // room before the heading.
    let base_fixed = 2. * OUTER_PAD + ink + boxes + pill;
    let fixed = base_fixed + 2. * SEARCH_CLEAR;
    let gap_count = (visible_count + 1) as f32 + 3.;
    let gaps_minus_one = gap_count - 1.;
    // Middle-end and Right-start contribute one gap between them to the clear space.
    let room = |g: u8| width - fixed - gaps_minus_one * f32::from(g);
    let min_title = natural.min(NAME_FIRST);
    let spacious_title = natural.min(200.).min(room(*GAPS.start()));
    if spacious_title >= min_title.max(keep_title) {
        let widest = GAPS.rev().find(|&g| room(g) >= spacious_title)?;
        let gap = f32::from(widest);
        let extra = (room(widest) - spacious_title).max(0.);
        let grow = extra.min((FULLSCREEN_SEARCH_MAX - pill).max(0.));
        let search_width = pill + grow;
        let side = SEARCH_CLEAR - gap / 2. + (extra - grow) / 2.;
        return Some((spacious_title, gap, side, search_width));
    }

    // Compact full-screen tier for MacBook displays running Larger Text scaling
    // (such as a 16-inch MacBook Pro at 1312 pt or 1168 pt logical width):
    // keep every full-screen tool and the full 160 pt Search pill visible by
    // smoothly compressing icon gaps (16..28 pt) and Search clear space (22..65 pt).
    let compact_fixed = base_fixed + 2. * COMPACT_SEARCH_CLEAR_MIN;
    let compact_room = width - compact_fixed - gaps_minus_one * COMPACT_GAP_MIN;
    let title_width = natural.min(200.).min(compact_room);
    if title_width < min_title {
        return None;
    }
    let min_budget = gaps_minus_one * COMPACT_GAP_MIN + 2. * COMPACT_SEARCH_CLEAR_MIN;
    let max_gap = f32::from(*GAPS.start());
    let max_budget = gaps_minus_one * max_gap + 2. * SEARCH_CLEAR;
    let spare = (width - base_fixed - title_width).max(min_budget);
    let blend = ((spare - min_budget) / (max_budget - min_budget)).clamp(0., 1.);
    let gap = (COMPACT_GAP_MIN + blend * (max_gap - COMPACT_GAP_MIN))
        .floor()
        .clamp(COMPACT_GAP_MIN, max_gap);
    let search_clear = ((spare - gaps_minus_one * gap) / 2.).max(COMPACT_SEARCH_CLEAR_MIN);
    let side = search_clear - gap / 2.;
    Some((title_width, gap, side, pill))
}

/// While a search is typed, Search widens to `pill` (room for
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
    let widened = spacing_with_search(
        width,
        natural,
        scale,
        layout,
        &fit.hidden,
        pill,
        fit.title_width,
    );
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
            name_shift,
            name_space,
            title_width,
            gap,
            side,
            search_width,
            hidden,
        });
    }
    for &item in &HIDE_ORDER {
        if layout.location(item).is_some() && !keep_visible.contains(&item) {
            hidden.push(item);
            if let Some((title_width, gap, side, search_width)) =
                spacing_for_layout(width, natural, scale, layout, &hidden)
            {
                let (name_shift, name_space) =
                    equal_gaps(gap, side, 0., name_slack(name, natural, title_width, scale));
                return Some(FullFit {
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
                include_laser: true,
            });
        }
    }
    spacing_for_layout(width, natural, scale, &standard, &[]).map(
        |(title_width, gap, side, search_width)| Spacing {
            title_width,
            gap,
            side,
            search_width,
            include_laser: false,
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
                let width = item.glyph().width_at(scale) + fit.gap;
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
    let mut x = OUTER_PAD;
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
    ) -> (FullLayout, Vec<Item>) {
        if customizing {
            return (self.full_screen_bar.clone(), Vec::new());
        }
        let need_temp_laser =
            self.laser.active && self.full_screen_bar.location(Item::Laser).is_none();
        let need_temp_note = viewer.edit.tool == crate::pdf::markup::Tool::Note
            && !self.markup_bar
            && self.full_screen_bar.location(Item::AddNote).is_none();
        if !need_temp_laser && !need_temp_note {
            return (self.full_screen_bar.clone(), Vec::new());
        }
        let mut tmp = self.full_screen_bar.clone();
        let mut keep_visible = Vec::new();
        if need_temp_note {
            insert_middle_before_undo(&mut tmp, Item::AddNote);
            keep_visible.push(Item::AddNote);
        }
        if need_temp_laser {
            insert_right_before_mark_up(&mut tmp, Item::Laser);
            keep_visible.push(Item::Laser);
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
        let (bar_layout, keep_visible) = self.full_screen_bar_effective(viewer, arranged.is_some());
        let fit = fit_layout(width, name, natural, scale, &bar_layout, &keep_visible)?;
        let fit = if viewer.search.query.is_empty() || arranged.is_some() {
            fit
        } else {
            let pill = SearchSizes::searching(scale).cap;
            widen_for_search(fit, width, name, natural, scale, &bar_layout, pill)
        };
        let heading = self.heading_ink(viewer, name, page, fit.title_width);
        let fit = fit.even((heading.left, heading.right));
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
            iced::widget::Row::with_children(placed.into_iter().map(|placement| {
                let glyph = self.ordinary_glyph(viewer, placement.item);
                match arranged {
                    Some(state) => {
                        let button = bar::arranged_glyph(
                            glyph,
                            placement.width,
                            0.,
                            scale,
                            bar::Arrangement::Tool {
                                selected: state.selected == Some(placement.item),
                                dragging: state.active_drag().is_some(),
                                source: state
                                    .active_drag()
                                    .is_some_and(|drag| drag.item == placement.item),
                            },
                        );
                        #[cfg(test)]
                        return container(button)
                            .id(layout_tests::arranged_tool_id(placement.item))
                            .into();
                        #[cfg(not(test))]
                        button
                    }
                    None => self.reading_button(viewer, glyph, gap),
                }
            }))
            .align_y(Center)
        };
        let inert = arranged.is_some();
        let choices = |icons: [Glyph; 2]| {
            let width = choice_width(icons, scale);
            let row = iced::widget::Row::with_children(icons.into_iter().map(|g| {
                let active = Self::reading_active(viewer, g);
                if inert {
                    bar::inert_boxed_glyph(g, active, width, scale)
                } else {
                    bar::boxed_glyph(
                        g,
                        tip(g),
                        self.bar_message(viewer, g),
                        active,
                        width,
                        scale,
                    )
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
        let more = if inert {
            bar::arranged_glyph(
                Glyph::More,
                Glyph::More.width_at(scale) + gap,
                0.,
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
                    .map(|item| self.ordinary_glyph(viewer, item))
                    .collect()
            } else {
                Vec::new()
            };
            self.more_button(viewer, missing, gap, 0., true)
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
        Some(
            container(row)
                .padding([0., OUTER_PAD])
                .height(Fill)
                .align_y(Center)
                .into(),
        )
    }
}
