//! Toolbar arrangement and hit geometry, independent of iced widgets.

mod keyboard;
mod model;

pub(crate) use model::Item;
pub use model::{BarLayout, FullLayout, Layout};

use super::fullscreen;
use super::{BarScale, Glyph, LEFT, OrdinaryBar, RIGHT};
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::{Point, Rectangle, Size, Vector};
use prev_store::settings::{FullScreenBar, MarkupBar, MarkupItem, ReadingBar, ReadingTool};

pub(super) fn reading_items(target: TargetBar) -> impl Iterator<Item = Item> {
    Item::ALL.into_iter().filter(move |i| {
        target == TargetBar::Window || !matches!(i, Item::OnePage | Item::TwoPages)
    })
}

pub(crate) const HIDE_ORDER: [Item; 21] = [
    Item::Split,
    Item::Laser,
    Item::ZoomOut,
    Item::ZoomIn,
    Item::TwoPages,
    Item::OnePage,
    Item::AddNote,
    Item::Redo,
    Item::Undo,
    Item::RotateLeft,
    Item::Bookmark,
    Item::Assistant,
    Item::Share,
    Item::Info,
    Item::FitPage,
    Item::RotateRight,
    Item::FitWidth,
    Item::MarkUp,
    Item::Back,
    Item::Forward,
    Item::Sidebar,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Zone {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TargetBar {
    #[default]
    Window,
    FullScreen,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Gap {
    pub zone: Zone,
    /// Insertion index in the full zone, including hidden items.
    pub index: usize,
    pub x: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Target {
    Gap(Gap),
    Strip {
        index: usize,
        x: f32,
        dock: Option<(f32, f32)>,
    },
    Tray,
    Nowhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Bar(Zone, usize),
    Strip,
    Tray,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Drag {
    /// The only drag without a single item is the default markup set.
    pub item: Option<Item>,
    pub source: Source,
    pub press: Point,
    pub grab: Vector,
    pub at: Point,
    pub started: bool,
    pub target: Target,
}

#[derive(Debug, Default)]
pub(crate) struct Customizing {
    pub target: TargetBar,
    pub drag: Option<Drag>,
    pub selected: Option<Item>,
    pub strip_selected: bool,
    pub scroll_y: f32,
    pub tray_selected: Option<Item>,
}

impl Customizing {
    pub fn for_target(target: TargetBar) -> Self {
        Self {
            target,
            ..Default::default()
        }
    }

    pub fn active_drag(&self) -> Option<Drag> {
        self.drag.filter(|drag| drag.started)
    }

    pub(super) fn press<const WIDE: bool>(
        &mut self,
        p: Point,
        g: &Geometry,
        layout: &BarLayout<WIDE>,
    ) -> bool {
        let hit = g
            .tools
            .iter()
            .find(|(_, rect)| rect.contains(p))
            .map(|&(item, rect)| {
                (
                    item,
                    rect,
                    layout
                        .location(item)
                        .map_or(Source::Tray, |(z, i)| Source::Bar(z, i)),
                )
            })
            .or_else(|| {
                g.strip_tools
                    .iter()
                    .find(|(_, rect)| rect.contains(p))
                    .map(|&(item, rect)| (item, rect, Source::Strip))
            })
            .or_else(|| {
                g.tiles
                    .iter()
                    .find(|(_, rect)| rect.contains(p))
                    .map(|&(item, rect)| (item, rect, Source::Tray))
            })
            .or_else(|| {
                g.near(p).map(|(item, rect, strip)| {
                    let source = if strip {
                        Source::Strip
                    } else {
                        layout
                            .location(item)
                            .map_or(Source::Tray, |(z, i)| Source::Bar(z, i))
                    };
                    (item, rect, source)
                })
            });
        let hit = hit
            .map(|(item, rect, source)| (Some(item), rect, source))
            .or_else(|| {
                g.defaults
                    .filter(|rect| rect.contains(p))
                    .map(|rect| (None, rect, Source::Tray))
            });
        if let Some((item, rect, source)) = hit {
            self.drag = Some(Drag {
                item,
                source,
                press: p,
                at: p,
                grab: p - rect.center(),
                started: false,
                target: Target::Nowhere,
            });
        }
        hit.is_some() || g.bar.contains(p)
    }

    pub(super) fn moved(&mut self, p: Point, g: &Geometry, window: Size) {
        if let Some(drag) = &mut self.drag {
            drag.at = p;
            drag.started |= p.distance(drag.press) > 4.;
            if drag.started {
                drag.target = g.target(p, window, drag);
            }
        }
    }

    pub fn left_window(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.target = Target::Nowhere;
        }
    }

    /// The same drop operation handles either size of reading bar. A tray
    /// addition never consumes an existing copy on the opposite row.
    pub(super) fn released(
        &mut self,
        p: Option<Point>,
        g: &Geometry,
        window: Size,
        reading: &mut Layout,
        full: &mut FullLayout,
        strip: &mut MarkupBar,
    ) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let Some(p) = p.filter(|p| Rectangle::with_size(window).contains(*p)) else {
            return false;
        };
        let moved = drag.started || p.distance(drag.press) > 4.;
        let Some(item) = drag.item else {
            if (!moved && g.defaults.is_some_and(|rect| rect.contains(p)))
                || (moved && matches!(g.target(p, window, &drag), Target::Strip { .. }))
            {
                self.selected = None;
                self.tray_selected = None;
                let before = std::mem::take(strip);
                return *strip != before;
            }
            return false;
        };
        let destination = if moved {
            g.target(p, window, &drag)
        } else if drag.source == Source::Tray {
            return self.add(item, matches!(item, Item::Markup(_)), reading, full, strip);
        } else {
            self.select(item, drag.source == Source::Strip);
            return false;
        };
        self.place(item, drag.source, destination, reading, full, strip)
    }

    pub(super) fn select(&mut self, item: Item, strip: bool) {
        self.tray_selected = None;
        self.selected = Some(item);
        self.strip_selected = strip;
    }

    fn reading_end(&self, reading: &Layout, full: &FullLayout) -> Target {
        let index = if self.target == TargetBar::FullScreen {
            full.right.len()
        } else {
            reading.right.len()
        };
        Target::Gap(Gap {
            zone: Zone::Right,
            index,
            x: 0.,
        })
    }

    pub(super) fn add(
        &mut self,
        item: Item,
        to_strip: bool,
        reading: &mut Layout,
        full: &mut FullLayout,
        strip: &mut MarkupBar,
    ) -> bool {
        if to_strip && strip.items.contains(&item.on_strip())
            || !to_strip
                && match self.target {
                    TargetBar::Window => reading.location(item).is_some(),
                    TargetBar::FullScreen => full.location(item).is_some(),
                }
        {
            self.select(item, to_strip);
            return false;
        }
        let target = if to_strip {
            Target::Strip {
                index: super::super::markup_ui::arranging::click_destination(
                    strip,
                    item.on_strip(),
                ),
                x: 0.,
                dock: None,
            }
        } else {
            self.reading_end(reading, full)
        };
        self.place(item, Source::Tray, target, reading, full, strip)
    }

    pub(super) fn place(
        &mut self,
        item: Item,
        source: Source,
        target: Target,
        reading: &mut Layout,
        full: &mut FullLayout,
        strip: &mut MarkupBar,
    ) -> bool {
        if target == Target::Nowhere
            || (matches!(target, Target::Gap(_))
                && self.target == TargetBar::FullScreen
                && matches!(item, Item::OnePage | Item::TwoPages))
        {
            return false;
        }
        let mut changed = false;
        if matches!(source, Source::Bar(..)) || matches!(target, Target::Gap(_)) {
            match self.target {
                TargetBar::Window => {
                    if let Some(layout) = reading.apply(item, target) {
                        *reading = layout;
                        changed = true;
                    }
                }
                TargetBar::FullScreen => {
                    if let Some(layout) = full.apply(item, target) {
                        *full = layout;
                        changed = true;
                    }
                }
            }
        }
        if source == Source::Strip || matches!(target, Target::Strip { .. }) {
            let index = match target {
                Target::Strip { index, .. } => Some(index),
                _ => None,
            };
            let next = super::super::markup_ui::arranging::dropped(strip, item.on_strip(), index);
            changed |= next != *strip;
            *strip = next;
        }
        match target {
            Target::Gap(_) => self.select(item, false),
            Target::Strip { .. } => self.select(item, true),
            Target::Tray => {
                self.selected = None;
                self.tray_selected = None;
            }
            Target::Nowhere => {}
        }
        changed
    }
}

pub(super) struct Placement {
    pub item: Item,
    pub index: usize,
    pub start: f32,
    pub width: f32,
}

pub(super) struct Zones {
    pub left: Vec<Placement>,
    pub middle: Vec<Placement>,
    pub middle_start: f32,
    pub right: Vec<Placement>,
    pub right_start: f32,
    #[cfg(test)]
    pub name_start: f32,
    #[cfg(test)]
    pub search_start: f32,
}

pub(super) fn place_zones<const WIDE: bool>(
    fit: &OrdinaryBar,
    layout: &BarLayout<WIDE>,
    scale: BarScale,
) -> Zones {
    let place = |zone, x: &mut f32| {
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
    let mut x = fit.leading;
    let left = place(Zone::Left, &mut x);
    // Sum in the same order as the intervening widgets in the bar's row.
    if WIDE {
        fullscreen::advance_choices(&mut x, fit.gap, scale);
    }
    let middle_start = x;
    let middle = place(Zone::Middle, &mut x);
    x += fit.before_zoom + fit.zoom;
    x += fit.left_to_title;
    #[cfg(test)]
    let name_start = x;
    x += fit.title_width;
    x += fit.between;
    #[cfg(test)]
    let search_start = x;
    x += fit.search_width;
    if fit.compact {
        // The Search icon sits beside the name.
        x += Glyph::SearchTool.width_at(scale) + fit.gap;
    }
    x += fit.after_search;
    let right_start = x;
    let right = place(Zone::Right, &mut x);
    Zones {
        left,
        middle,
        middle_start,
        #[cfg(test)]
        name_start,
        #[cfg(test)]
        search_start,
        right,
        right_start,
    }
}

pub(in crate::pdf::window) struct Geometry {
    pub bar: Rectangle,
    pub tools: Vec<(Item, Rectangle)>,
    pub gaps: Vec<Gap>,
    pub tray: Rectangle,
    pub strip_tools: Vec<(Item, Rectangle)>,
    pub strip_count: usize,
    pub strip_indices: Vec<usize>,
    pub tiles: Vec<(Item, Rectangle)>,
    pub defaults: Option<Rectangle>,
}

/// How far past the edge of a tool on the bar, or of a capsule on the Mark up
/// row, a press still takes it while customizing.
const GRAB_SLOP: f32 = 5.;

impl Geometry {
    /// The tool or capsule a press at `p` beside all of them takes: the one
    /// whose edge is nearest, within `GRAB_SLOP`, and whether it is on the
    /// Mark up row. Only the bar and that row: while customizing, this layer
    /// alone answers presses there, so the reach takes nothing from another
    /// control. The tray's cards keep their exact edges beside the sheet's
    /// own buttons.
    fn near(&self, p: Point) -> Option<(Item, Rectangle, bool)> {
        if self.tray.height > 0. && p.y >= self.tray.y {
            return None;
        }
        let outside = |rect: &Rectangle| {
            let dx = (rect.x - p.x).max(p.x - (rect.x + rect.width)).max(0.);
            let dy = (rect.y - p.y).max(p.y - (rect.y + rect.height)).max(0.);
            (dx <= GRAB_SLOP && dy <= GRAB_SLOP).then_some(dx * dx + dy * dy)
        };
        let bar = self.tools.iter().map(|tool| (tool, false));
        let strip = self.strip_tools.iter().map(|tool| (tool, true));
        bar.chain(strip)
            .filter_map(|(&(item, rect), strip)| Some((item, rect, strip, outside(&rect)?)))
            .min_by(|a, b| a.3.total_cmp(&b.3))
            .map(|(item, rect, strip, _)| (item, rect, strip))
    }

    /// Whether a press at `p` takes something to drag: a tool, a capsule or
    /// a card under it, the default set, or a tool or capsule within reach.
    pub(super) fn grabs(&self, p: Point) -> bool {
        self.tools
            .iter()
            .chain(&self.strip_tools)
            .chain(&self.tiles)
            .any(|(_, rect)| rect.contains(p))
            || self.defaults.is_some_and(|rect| rect.contains(p))
            || self.near(p).is_some()
    }

    /// Whether `p` is beside every tool and capsule but within reach of one,
    /// where the pointer shows the open hand their faces show.
    pub(super) fn within_reach(&self, p: Point) -> bool {
        !self
            .tools
            .iter()
            .chain(&self.strip_tools)
            .any(|(_, rect)| rect.contains(p))
            && self.near(p).is_some()
    }

    fn target(&self, p: Point, window: Size, drag: &Drag) -> Target {
        if !Rectangle::with_size(window).contains(p) {
            return Target::Nowhere;
        }
        if p.y <= self.bar.height {
            if drag.item.is_none() {
                return Target::Nowhere;
            }
            // Right gaps come last, so min_by_key's first-wins rule is
            // reversed here before comparing distances.
            return self
                .gaps
                .iter()
                .rev()
                .min_by(|a, b| (a.x - p.x).abs().total_cmp(&(b.x - p.x).abs()))
                .copied()
                .map_or(Target::Nowhere, Target::Gap);
        }
        if p.y < self.tray.y {
            let slots = &self.strip_tools;
            let mut dock = None;
            let mut before = slots
                .iter()
                .position(|(_, rect)| p.x < rect.center_x())
                .unwrap_or(slots.len());
            if let Some(parent) = drag.item.and_then(|item| item.on_strip().parent())
                && let Some(start) = slots.iter().position(|(i, _)| i.on_strip() == parent)
            {
                let mut end = start;
                while end + 1 < slots.len() && slots[end + 1].0.on_strip().parent() == Some(parent)
                {
                    end += 1;
                }
                let left = slots[start].1.x;
                let right = slots[end].1.x + slots[end].1.width;
                if (left - 18. ..=right + 18.).contains(&p.x) {
                    before = end + 1;
                    dock = Some((left, right));
                }
            }
            let x = slots.get(before).map_or_else(
                || slots.last().map_or(8., |(_, r)| r.x + r.width + 1.),
                |(_, r)| r.x - 1.,
            );
            return Target::Strip {
                index: self
                    .strip_indices
                    .get(before)
                    .copied()
                    .unwrap_or(self.strip_count),
                x,
                dock,
            };
        }
        match drag.source {
            Source::Bar(..) | Source::Strip => Target::Tray,
            Source::Tray => Target::Nowhere,
        }
    }
}

pub(super) fn geometry<const WIDE: bool>(
    width: f32,
    fit: &OrdinaryBar,
    layout: &BarLayout<WIDE>,
    scale: BarScale,
    bar_height: f32,
) -> Geometry {
    let zones = place_zones(fit, layout, scale);
    let height = scale.points(26.);
    let y = (bar_height - height) / 2.;
    let mut tools = Vec::new();
    let mut gaps = Vec::new();
    for (zone, start, placed) in [
        (Zone::Left, fit.leading, zones.left),
        (Zone::Middle, zones.middle_start, zones.middle),
        (Zone::Right, zones.right_start, zones.right),
    ] {
        if !WIDE && zone == Zone::Middle {
            continue;
        }
        gaps.push(Gap {
            zone,
            index: 0,
            x: start,
        });
        for placement in placed {
            tools.push((
                placement.item,
                Rectangle {
                    x: placement.start,
                    y,
                    width: placement.width,
                    height,
                },
            ));
            gaps.push(Gap {
                zone,
                index: placement.index + 1,
                x: placement.start + placement.width,
            });
        }
    }
    Geometry {
        bar: Rectangle::with_size(Size::new(width, bar_height)),
        tools,
        gaps,
        tray: Rectangle::default(),
        tiles: Vec::new(),
        defaults: None,
        strip_tools: Vec::new(),
        strip_count: 0,
        strip_indices: Vec::new(),
    }
}

#[derive(Debug, Clone)]
pub enum Customize {
    Open,
    Press(Point, Size),
    Move(Point, Size),
    Release(Option<Point>, Size),
    Leave,
    Key(Key),
    BackTab,
    Tab { backward: bool, size: Size },
    Scroll(f32),
    ResetStrip,
    Reset,
    Done,
}

#[cfg(test)]
pub(super) mod tests;
