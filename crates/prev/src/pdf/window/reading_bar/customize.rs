//! Toolbar arrangement and hit geometry, independent of iced widgets.
use super::fullscreen::{self, FullFit};
use super::{BarScale, Glyph, LEFT, OrdinaryBar, RIGHT};
use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::{Point, Rectangle, Size, Vector};
use prev_store::settings::{FullScreenBar, MarkupBar, MarkupItem, ReadingBar, ReadingTool};

macro_rules! items {
    ($($item:ident => ($key:literal, $glyph:ident, $label:literal)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub(crate) enum Item { $($item),+, Markup(MarkupItem) }

        impl Item {
            pub const ALL: [Self; 20] = [$(Self::$item),+];

            pub fn key(self) -> String {
                match self {
                    $(Self::$item => $key.to_owned()),+,
                    Self::Markup(mark) => mark.toolbar_key().expect("normalized toolbar item"),
                }
            }

            pub fn on_strip(self) -> MarkupItem {
                match self {
                    $(Self::$item => MarkupItem::Reading(ReadingTool::$item)),+,
                    Self::Markup(item) => item,
                }
            }

            pub fn from_strip(item: MarkupItem) -> Self {
                match item {
                    $(MarkupItem::Reading(ReadingTool::$item) => Self::$item),+,
                    mark => Self::Markup(mark),
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                let key = key.trim();
                if key.eq_ignore_ascii_case("notes") {
                    return Some(Self::AddNote);
                }
                $(if key.eq_ignore_ascii_case($key) { return Some(Self::$item); })+
                MarkupItem::from_toolbar_key(key).map(Self::Markup)
            }

            pub fn glyph(self) -> Glyph {
                match self {
                    $(Self::$item => Glyph::$glyph),+,
                    Self::Markup(_) => unreachable!("markup has its own toolbar face"),
                }
            }

            pub fn width_at(self, scale: BarScale) -> f32 {
                match self {
                    Self::Markup(item) if item.parent().is_some() => 52.,
                    Self::Markup(MarkupItem::Favorite(_)) => 25.,
                    Self::Markup(_) => 18.,
                    _ => self.glyph().width_at(scale),
                }
            }

            pub fn label(self) -> String {
                match self {
                    $(Self::$item => crate::fl!($label)),+,
                    Self::Markup(item) => super::super::markup_ui::capsules::label(item),
                }
            }
        }
    };
}

items! {
    Sidebar => ("sidebar", Sidebar, "toolbar-item-sidebar"),
    Back => ("back", Back, "toolbar-item-back"),
    Forward => ("forward", Forward, "toolbar-item-forward"),
    Assistant => ("assistant", Assistant, "toolbar-item-assistant"),
    FitWidth => ("fit-width", Width, "toolbar-item-fit-width"),
    FitPage => ("fit-page", Page, "toolbar-item-fit-page"),
    RotateRight => ("rotate-right", Rotate, "toolbar-item-rotate-right"),
    MarkUp => ("mark-up", Pen, "toolbar-item-mark-up"),
    Info => ("info", Info, "toolbar-item-info"),
    Share => ("share", Share, "toolbar-item-share"),
    Bookmark => ("bookmark", Bookmark, "toolbar-item-bookmark"),
    AddNote => ("add-note", AddNote, "toolbar-item-add-note"),
    Undo => ("undo", Undo, "toolbar-item-undo"),
    Redo => ("redo", Redo, "toolbar-item-redo"),
    RotateLeft => ("rotate-left", RotateLeft, "toolbar-item-rotate-left"),
    ZoomOut => ("zoom-out", ZoomOut, "toolbar-item-zoom-out"),
    ZoomIn => ("zoom-in", ZoomIn, "toolbar-item-zoom-in"),
    OnePage => ("one-page", OneColumn, "toolbar-item-one-page"),
    TwoPages => ("two-pages", TwoPages, "toolbar-item-two-pages"),
    Laser => ("laser", Laser, "toolbar-item-laser"),
}

pub(crate) const HIDE_ORDER: [Item; 20] = [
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
    Item::Sidebar,
    Item::Back,
    Item::Forward,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub(super) left: Vec<Item>,
    pub(super) right: Vec<Item>,
}

impl Layout {
    pub fn standard() -> Self {
        let item = |g| {
            Item::ALL
                .into_iter()
                .find(|item| item.glyph() == g)
                .unwrap()
        };
        Self {
            left: LEFT.into_iter().map(item).collect(),
            right: RIGHT[..7].iter().copied().map(item).collect(),
        }
    }

    pub fn is_standard(&self) -> bool {
        *self == Self::standard()
    }

    #[cfg(test)]
    pub(super) fn tray(&self) -> Vec<Item> {
        Item::ALL
            .into_iter()
            .filter(|&item| self.location(item).is_none())
            .collect()
    }

    pub fn from_settings(saved: Option<&ReadingBar>) -> Self {
        let Some(saved) = saved else {
            return Self::standard();
        };
        let mut seen = Vec::new();
        let mut parse = |keys: &[String]| {
            keys.iter()
                .filter_map(|key| Item::from_key(key))
                .filter(|item| {
                    if seen.contains(item) {
                        return false;
                    }
                    seen.push(*item);
                    true
                })
                .collect()
        };
        Self {
            left: parse(&saved.left),
            right: parse(&saved.right),
        }
    }

    pub fn to_settings(&self) -> Option<ReadingBar> {
        (!self.is_standard()).then(|| ReadingBar {
            left: self.left.iter().map(|item| item.key()).collect(),
            right: self.right.iter().map(|item| item.key()).collect(),
        })
    }

    pub(super) fn zone(&self, zone: Zone) -> &[Item] {
        match zone {
            Zone::Left => &self.left,
            Zone::Middle => &[],
            Zone::Right => &self.right,
        }
    }

    fn zone_mut(&mut self, zone: Zone) -> Option<&mut Vec<Item>> {
        match zone {
            Zone::Left => Some(&mut self.left),
            Zone::Middle => None,
            Zone::Right => Some(&mut self.right),
        }
    }

    pub(super) fn location(&self, item: Item) -> Option<(Zone, usize)> {
        [Zone::Left, Zone::Right].into_iter().find_map(|zone| {
            self.zone(zone)
                .iter()
                .position(|&at| at == item)
                .map(|index| (zone, index))
        })
    }

    pub(super) fn tools(&self) -> impl Iterator<Item = Item> + '_ {
        self.left.iter().chain(&self.right).copied()
    }

    pub(super) fn apply(&self, item: Item, target: Target) -> Option<Self> {
        if target == Target::Nowhere {
            return None;
        }
        let mut changed = self.clone();
        let source = self.location(item);
        if let Some((zone, index)) = source {
            changed.zone_mut(zone)?.remove(index);
        }
        if let Target::Gap(gap) = target {
            let shift = usize::from(
                source.is_some_and(|(zone, index)| zone == gap.zone && index < gap.index),
            );
            let target_zone = changed.zone_mut(gap.zone)?;
            let at = (gap.index - shift).min(target_zone.len());
            target_zone.insert(at, item);
        }
        (changed != *self).then_some(changed)
    }
}

/// Movable tool arrangement for the wide full-screen PDF reading bar (Wish #125).
/// Kept completely separate from `[reading-bar]` so full-screen edits never disturb
/// windowed presets and missing settings render pixel-identical to standard full screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullLayout {
    pub(super) left: Vec<Item>,
    pub(super) middle: Vec<Item>,
    pub(super) right: Vec<Item>,
}

impl FullLayout {
    pub(crate) const DEFAULT_LEFT: [Item; 3] = [Item::Sidebar, Item::Back, Item::Forward];
    pub(crate) const DEFAULT_MIDDLE: [Item; 6] = [
        Item::ZoomOut,
        Item::ZoomIn,
        Item::Bookmark,
        Item::AddNote,
        Item::Undo,
        Item::Redo,
    ];
    pub(crate) const DEFAULT_RIGHT: [Item; 8] = [
        Item::Assistant,
        Item::FitWidth,
        Item::FitPage,
        Item::RotateLeft,
        Item::RotateRight,
        Item::MarkUp,
        Item::Info,
        Item::Share,
    ];

    pub fn standard() -> Self {
        Self {
            left: Self::DEFAULT_LEFT.to_vec(),
            middle: Self::DEFAULT_MIDDLE.to_vec(),
            right: Self::DEFAULT_RIGHT.to_vec(),
        }
    }

    pub fn is_standard(&self) -> bool {
        self.left == Self::DEFAULT_LEFT
            && self.middle == Self::DEFAULT_MIDDLE
            && self.right == Self::DEFAULT_RIGHT
    }

    #[cfg(test)]
    pub(super) fn tray(&self) -> Vec<Item> {
        Item::ALL
            .into_iter()
            .filter(|&item| {
                !matches!(item, Item::OnePage | Item::TwoPages) && self.location(item).is_none()
            })
            .collect()
    }

    pub fn from_settings(saved: Option<&FullScreenBar>) -> Self {
        let Some(saved) = saved else {
            return Self::standard();
        };
        let mut seen = Vec::new();
        let mut parse = |keys: &[String]| {
            keys.iter()
                .filter_map(|key| Item::from_key(key))
                .filter(|item| !matches!(item, Item::OnePage | Item::TwoPages))
                .filter(|item| {
                    if seen.contains(item) {
                        return false;
                    }
                    seen.push(*item);
                    true
                })
                .collect()
        };
        Self {
            left: parse(&saved.left),
            middle: parse(&saved.middle),
            right: parse(&saved.right),
        }
    }

    pub fn to_settings(&self) -> Option<FullScreenBar> {
        (!self.is_standard()).then(|| FullScreenBar {
            left: self.left.iter().map(|item| item.key()).collect(),
            middle: self.middle.iter().map(|item| item.key()).collect(),
            right: self.right.iter().map(|item| item.key()).collect(),
        })
    }

    pub(super) fn zone(&self, zone: Zone) -> &[Item] {
        match zone {
            Zone::Left => &self.left,
            Zone::Middle => &self.middle,
            Zone::Right => &self.right,
        }
    }

    fn zone_mut(&mut self, zone: Zone) -> &mut Vec<Item> {
        match zone {
            Zone::Left => &mut self.left,
            Zone::Middle => &mut self.middle,
            Zone::Right => &mut self.right,
        }
    }

    pub(super) fn location(&self, item: Item) -> Option<(Zone, usize)> {
        [Zone::Left, Zone::Middle, Zone::Right]
            .into_iter()
            .find_map(|zone| {
                self.zone(zone)
                    .iter()
                    .position(|&at| at == item)
                    .map(|index| (zone, index))
            })
    }

    pub(super) fn tools(&self) -> impl Iterator<Item = Item> + '_ {
        self.left
            .iter()
            .chain(&self.middle)
            .chain(&self.right)
            .copied()
    }

    pub(super) fn apply(&self, item: Item, target: Target) -> Option<Self> {
        if target == Target::Nowhere || matches!(item, Item::OnePage | Item::TwoPages) {
            return None;
        }
        let mut changed = self.clone();
        let source = self.location(item);
        if let Some((zone, index)) = source {
            changed.zone_mut(zone).remove(index);
        }
        if let Target::Gap(gap) = target {
            let shift = usize::from(
                source.is_some_and(|(zone, index)| zone == gap.zone && index < gap.index),
            );
            let target_zone = changed.zone_mut(gap.zone);
            let at = (gap.index - shift).min(target_zone.len());
            target_zone.insert(at, item);
        }
        (changed != *self).then_some(changed)
    }
}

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

    pub(super) fn press(&mut self, p: Point, g: &Geometry, layout: &Layout) -> bool {
        self.press_with(p, g, |item| layout.location(item))
    }

    pub(super) fn press_full(&mut self, p: Point, g: &Geometry, layout: &FullLayout) -> bool {
        self.press_with(p, g, |item| layout.location(item))
    }

    fn press_with(
        &mut self,
        p: Point,
        g: &Geometry,
        locate: impl Fn(Item) -> Option<(Zone, usize)>,
    ) -> bool {
        let hit = g
            .tools
            .iter()
            .find(|(_, rect)| rect.contains(p))
            .map(|&(item, rect)| {
                (
                    item,
                    rect,
                    locate(item).map_or(Source::Tray, |(z, i)| Source::Bar(z, i)),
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

    pub(super) fn keyboard(
        &mut self,
        key: &Key,
        reverse: bool,
        reading: &mut Layout,
        full: &mut FullLayout,
        strip: &mut MarkupBar,
        tray: &[Item],
    ) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if key.as_ref() == Key::Named(Named::Tab) {
            let mut entries: Vec<_> = match self.target {
                TargetBar::Window => reading.tools().map(|i| (i, false, false)).collect(),
                TargetBar::FullScreen => full.tools().map(|i| (i, false, false)).collect(),
            };
            entries.extend(
                strip
                    .items
                    .iter()
                    .map(|&i| (Item::from_strip(i), true, false)),
            );
            entries.extend(tray.iter().map(|&i| (i, false, true)));
            if entries.is_empty() {
                return false;
            }
            let i = entries.iter().position(|&(i, strip, tray)| {
                if tray {
                    self.tray_selected == Some(i)
                } else {
                    self.selected == Some(i) && self.strip_selected == strip
                }
            });
            let at = if reverse {
                (i.unwrap_or(0) + entries.len() - 1) % entries.len()
            } else {
                i.map_or(0, |i| (i + 1) % entries.len())
            };
            let (item, on_strip, in_tray) = entries[at];
            self.select(item, on_strip);
            if in_tray {
                self.selected = None;
                self.tray_selected = Some(item);
            }
            return false;
        }
        if let Some(item) = self.tray_selected {
            return match key.as_ref() {
                Key::Named(Named::ArrowUp) => self.add(item, false, reading, full, strip),
                Key::Named(Named::ArrowDown) => self.add(item, true, reading, full, strip),
                Key::Named(Named::Space) => {
                    self.add(item, matches!(item, Item::Markup(_)), reading, full, strip)
                }
                _ => false,
            };
        }
        let Some(item) = self.selected else {
            return false;
        };
        if self.strip_selected {
            let Some(index) = strip.items.iter().position(|&i| i == item.on_strip()) else {
                return false;
            };
            let destination = match key.as_ref() {
                Key::Named(Named::ArrowUp) => self.reading_end(reading, full),
                Key::Named(Named::Delete | Named::Backspace) => Target::Tray,
                Key::Named(Named::ArrowLeft) if index > 0 => Target::Strip {
                    index: index - 1,
                    x: 0.,
                    dock: None,
                },
                Key::Named(Named::ArrowRight) if index + 1 < strip.items.len() => Target::Strip {
                    index: index + 2,
                    x: 0.,
                    dock: None,
                },
                _ => return false,
            };
            return self.place(item, Source::Strip, destination, reading, full, strip);
        }
        if key.as_ref() == Key::Named(Named::ArrowDown) {
            let Some((z, i)) = (match self.target {
                TargetBar::Window => reading.location(item),
                TargetBar::FullScreen => full.location(item),
            }) else {
                return false;
            };
            let index =
                super::super::markup_ui::arranging::click_destination(strip, item.on_strip());
            return self.place(
                item,
                Source::Bar(z, i),
                Target::Strip {
                    index,
                    x: 0.,
                    dock: None,
                },
                reading,
                full,
                strip,
            );
        }
        match self.target {
            TargetBar::Window => {
                if let Some(layout) = self.key(key, reading) {
                    *reading = layout;
                    return true;
                }
            }
            TargetBar::FullScreen => {
                if let Some(layout) = self.key_full(key, full) {
                    *full = layout;
                    return true;
                }
            }
        }
        false
    }

    /// Returns true when Escape should leave customize mode.
    pub fn escape(&mut self) -> bool {
        self.drag.take().is_none_or(|drag| !drag.started)
    }

    pub fn takes_key(&self, key: &Key) -> bool {
        matches!(key.as_ref(), Key::Named(Named::Tab))
            || ((self.selected.is_some() || self.tray_selected.is_some())
                && matches!(
                    key.as_ref(),
                    Key::Named(
                        Named::ArrowUp
                            | Named::ArrowDown
                            | Named::ArrowLeft
                            | Named::ArrowRight
                            | Named::Delete
                            | Named::Backspace
                            | Named::Space
                    )
                ))
    }

    pub fn key(&mut self, key: &Key, layout: &Layout) -> Option<Layout> {
        let item = self.selected?;
        let (zone, index) = layout.location(item)?;
        let (zone, index) = match key.as_ref() {
            Key::Named(Named::ArrowLeft) if index > 0 => (zone, index - 1),
            Key::Named(Named::ArrowLeft) if zone == Zone::Right => (Zone::Left, layout.left.len()),
            Key::Named(Named::ArrowRight) if index + 1 < layout.zone(zone).len() => {
                (zone, index + 2)
            }
            Key::Named(Named::ArrowRight) if zone == Zone::Left => (Zone::Right, 0),
            Key::Named(Named::Backspace | Named::Delete) => {
                let changed = layout.apply(item, Target::Tray)?;
                let tools = changed.zone(zone);
                self.selected = tools.get(index).or_else(|| tools.last()).copied();
                return Some(changed);
            }
            _ => return None,
        };
        layout.apply(item, Target::Gap(Gap { zone, index, x: 0. }))
    }

    pub fn key_full(&mut self, key: &Key, layout: &FullLayout) -> Option<FullLayout> {
        let item = self.selected?;
        let (zone, index) = layout.location(item)?;
        let (zone, index) = match key.as_ref() {
            Key::Named(Named::ArrowLeft) if index > 0 => (zone, index - 1),
            Key::Named(Named::ArrowLeft) if zone == Zone::Right => {
                (Zone::Middle, layout.middle.len())
            }
            Key::Named(Named::ArrowLeft) if zone == Zone::Middle => (Zone::Left, layout.left.len()),
            Key::Named(Named::ArrowRight) if index + 1 < layout.zone(zone).len() => {
                (zone, index + 2)
            }
            Key::Named(Named::ArrowRight) if zone == Zone::Left => (Zone::Middle, 0),
            Key::Named(Named::ArrowRight) if zone == Zone::Middle => (Zone::Right, 0),
            Key::Named(Named::Backspace | Named::Delete) => {
                let changed = layout.apply(item, Target::Tray)?;
                let tools = changed.zone(zone);
                self.selected = tools.get(index).or_else(|| tools.last()).copied();
                return Some(changed);
            }
            _ => return None,
        };
        layout.apply(item, Target::Gap(Gap { zone, index, x: 0. }))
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
    pub right: Vec<Placement>,
    pub right_start: f32,
}

pub(super) fn place_zones(fit: &OrdinaryBar, layout: &Layout, scale: BarScale) -> Zones {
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
    x += fit.before_zoom + fit.zoom;
    x += fit.left_to_title;
    x += fit.title_width;
    x += fit.between;
    x += fit.search_width;
    if fit.compact {
        // The Search icon sits beside the name (wish #145).
        x += Glyph::SearchTool.width_at(scale) + fit.gap;
    }
    x += fit.remaining - fit.between;
    let right_start = x;
    let right = place(Zone::Right, &mut x);
    Zones {
        left,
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

impl Geometry {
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

pub(super) fn geometry(
    width: f32,
    fit: &OrdinaryBar,
    layout: &Layout,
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
        (Zone::Right, zones.right_start, zones.right),
    ] {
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

pub(super) fn full_geometry(
    width: f32,
    fit: &FullFit,
    layout: &FullLayout,
    scale: BarScale,
    bar_height: f32,
) -> Geometry {
    let zones = fullscreen::place_full_zones(fit, layout, scale);
    let height = scale.points(26.);
    let y = (bar_height - height) / 2.;
    let mut tools = Vec::new();
    let mut gaps = Vec::new();
    for (zone, start, placed) in [
        (Zone::Left, zones.left_start, zones.left),
        (Zone::Middle, zones.middle_start, zones.middle),
        (Zone::Right, zones.right_start, zones.right),
    ] {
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
pub(super) mod tests {
    use super::*;
    use Item::*;

    fn sized(layout: &Layout, width: f32) -> Geometry {
        let scale = BarScale::Windowed;
        let fit = OrdinaryBar::fit(width, false, scale, 144., 73., layout);
        let mut g = geometry(width, &fit, layout, scale, 54.);
        crate::pdf::window::markup_ui::arranging::SheetLayout::compute(
            Size::new(width, 646.),
            0.,
            TargetBar::Window,
            &[],
        )
        .attach(&mut g, &MarkupBar::default());
        g
    }

    fn release_reading(
        state: &mut Customizing,
        point: Point,
        g: &Geometry,
        window: Size,
        layout: &Layout,
    ) -> Option<Layout> {
        let mut after = layout.clone();
        let changed = state.released(
            Some(point),
            g,
            window,
            &mut after,
            &mut FullLayout::standard(),
            &mut MarkupBar::default(),
        );
        changed.then_some(after)
    }

    fn point(positions: &[(Item, Rectangle)], item: Item) -> Point {
        positions
            .iter()
            .find(|(at, _)| *at == item)
            .unwrap()
            .1
            .center()
    }

    fn drag(layout: &Layout, item: Item, end: Point, geometry: &Geometry) -> Option<Layout> {
        let mut state = Customizing::default();
        let from = if layout.location(item).is_some() {
            &geometry.tools
        } else {
            &geometry.tiles
        };
        assert!(state.press(point(from, item), geometry, layout));
        let window = Size::new(geometry.bar.width, 700.);
        state.moved(end, geometry, window);
        assert!(state.active_drag().is_some());
        release_reading(&mut state, end, geometry, window, layout)
    }

    fn gap(g: &Geometry, zone: Zone, index: usize) -> Point {
        let gap = g
            .gaps
            .iter()
            .find(|g| g.zone == zone && g.index == index)
            .unwrap();
        Point::new(gap.x, g.bar.center_y())
    }

    #[test]
    fn standard_layout_is_todays_bar() {
        let layout = Layout::standard();
        assert_eq!(
            layout.left.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
            LEFT
        );
        assert_eq!(
            layout.right.iter().map(|i| i.glyph()).collect::<Vec<_>>(),
            RIGHT[..7]
        );
        assert_eq!(
            layout.tray(),
            [
                Bookmark, AddNote, Undo, Redo, RotateLeft, ZoomOut, ZoomIn, OnePage, TwoPages,
                Laser
            ]
        );
        assert_eq!(Item::from_key("notes"), Some(AddNote));
        assert_eq!(Item::from_key("add-note"), Some(AddNote));
    }

    #[test]
    fn drag_from_tray_to_every_gap() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        assert_eq!(g.tray.y, 54. + 40.);
        assert!(g.tray.y + g.tray.height <= 700.);
        assert!(g.tray.contains(point(&g.tiles, Bookmark)));
        assert_eq!(g.gaps.len(), 12);
        for gap in &g.gaps {
            let after = drag(&layout, Bookmark, Point::new(gap.x, g.bar.center_y()), &g).unwrap();
            assert_eq!(after.location(Bookmark), Some((gap.zone, gap.index)));
        }
    }

    #[test]
    fn drag_out_removes_and_tray_restores_canonical_order() {
        let original = Layout::standard();
        let g = sized(&original, 889.);
        let layout = drag(&original, Share, Point::new(700., 500.), &g).unwrap();
        assert_eq!(layout.tray()[..2], [Share, Bookmark]);
        let g = sized(&layout, 889.);
        let layout = drag(&layout, Sidebar, Point::new(600., 130.), &g).unwrap();
        assert_eq!(layout.tray()[..3], [Sidebar, Share, Bookmark]);
    }

    #[test]
    fn reorder_within_left_and_within_right() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        for (item, zone, insertion, final_index) in [
            (Back, Zone::Left, 3, 2),
            (Back, Zone::Left, 0, 0),
            (FitPage, Zone::Right, 5, 4),
            (FitPage, Zone::Right, 0, 0),
        ] {
            let changed = drag(&layout, item, gap(&g, zone, insertion), &g).unwrap();
            assert_eq!(changed.location(item), Some((zone, final_index)));
            let other = if zone == Zone::Left {
                Zone::Right
            } else {
                Zone::Left
            };
            assert_eq!(changed.zone(other), layout.zone(other));
        }
    }

    #[test]
    fn cross_zone_moves() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        for (item, zone, index) in [
            (Back, Zone::Right, layout.right.len()),
            (Share, Zone::Left, 0),
        ] {
            let changed = drag(&layout, item, gap(&g, zone, index), &g).unwrap();
            assert_eq!(changed.location(item), Some((zone, index)));
        }
    }

    #[test]
    fn dropping_in_own_gap_is_no_change() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        for index in [1, 2] {
            assert!(drag(&layout, Back, gap(&g, Zone::Left, index), &g).is_none());
        }
    }

    #[test]
    fn under_threshold_release_selects_and_never_sends_a_command() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        let mut state = Customizing::default();
        let start = point(&g.tools, RotateRight);
        let end = start + Vector::new(0., 4.);
        let window = Size::new(889., 700.);
        assert!(state.press(start, &g, &layout));
        state.moved(end, &g, window);
        assert!(state.active_drag().is_none());
        assert!(release_reading(&mut state, end, &g, window, &layout).is_none());
        assert_eq!(state.selected, Some(RotateRight));
        assert!(state.drag.is_none());
    }

    #[test]
    fn tray_click_adds_before_more() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        let mut state = Customizing::default();
        let p = point(&g.tiles, Bookmark);
        assert!(state.press(p, &g, &layout));
        let changed = release_reading(&mut state, p, &g, Size::new(889., 700.), &layout).unwrap();
        assert_eq!(changed.right.last(), Some(&Bookmark));
        assert_eq!(state.selected, Some(Bookmark));
    }

    #[test]
    fn escape_cancels_a_drag_then_closes() {
        let layout = Layout::standard();
        let g = sized(&layout, 889.);
        let mut state = Customizing::default();
        assert!(state.press(point(&g.tiles, Bookmark), &g, &layout));
        state.moved(point(&g.tools, Share), &g, Size::new(889., 700.));
        assert!(!state.escape());
        assert!(state.drag.is_none());
        assert!(state.escape());
    }

    #[test]
    fn keys_move_across_zones_and_delete_returns_to_tray() {
        let mut state = Customizing {
            selected: Some(Assistant),
            ..Default::default()
        };
        let layout = Layout::standard();
        let changed = state.key(&Key::Named(Named::ArrowLeft), &layout).unwrap();
        assert_eq!(changed.left.last(), Some(&Assistant));
        let restored = state.key(&Key::Named(Named::ArrowRight), &changed).unwrap();
        assert_eq!(restored, layout);
        let removed = state.key(&Key::Named(Named::Backspace), &restored).unwrap();
        assert_eq!(removed.tray()[0], Assistant);
        assert_eq!(state.selected, Some(FitWidth));
        state.selected = Some(Sidebar);
        assert!(state.key(&Key::Named(Named::ArrowLeft), &removed).is_none());
    }

    #[test]
    fn no_duplicates_and_more_never_movable() {
        // Deterministic random input, with no dependency on a PRNG crate.
        let mut seed = 42_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 12
        };
        let mut layout = Layout::standard();
        for step in 0..2_000 {
            if step % 20 == 0 {
                layout = Layout {
                    left: Vec::new(),
                    right: Vec::new(),
                };
                for item in Item::ALL {
                    match random() % 3 {
                        0 => layout.left.push(item),
                        1 => layout.right.push(item),
                        _ => {}
                    }
                }
            }
            let width = 320. + (random() % 1409) as f32;
            let window = Size::new(width, 700.);
            let g = sized(&layout, width);
            let mut state = Customizing::default();
            let targets: Vec<_> = g.tools.iter().chain(&g.tiles).collect();
            let mut p = Point::new(width - 12., 27.); // More is swallowed, with no tool.
            if !targets.is_empty() && random() % 5 != 0 {
                p = targets[random() as usize % targets.len()].1.center();
            }
            state.press(p, &g, &layout);
            let end = Point::new((random() % 1840) as f32, (random() % 800) as f32);
            state.moved(end, &g, window);
            if let Some(after) = release_reading(&mut state, end, &g, window, &layout) {
                layout = after;
            }
            let items: Vec<_> = layout.tools().collect();
            assert_eq!(
                items.len(),
                items.iter().collect::<std::collections::HashSet<_>>().len()
            );
            assert!(!items.iter().any(|item| !matches!(item, Item::Markup(_))
                && matches!(item.glyph(), Glyph::More | Glyph::Search)));
        }
    }

    #[test]
    fn reset_gives_standard_and_writes_no_key() {
        use super::super::super::tests::open_test_pdf;
        let (_dir, mut pdf) = open_test_pdf();
        pdf.reading_bar.right.push(Bookmark);
        let _ = pdf.customize(Customize::Open);
        let _ = pdf.customize(Customize::Reset);
        assert_eq!(pdf.reading_bar, Layout::standard());
        assert!(pdf.reading_bar.to_settings().is_none());
    }

    #[test]
    fn damaged_names_are_discarded_and_empty_zones_are_honored() {
        let loaded = Layout::from_settings(Some(&ReadingBar {
            left: vec!["  SHARE ".into(), "title".into(), "search".into()],
            right: vec!["share".into(), "unknown".into(), "more".into()],
        }));
        assert_eq!(loaded.left, [Share]);
        assert!(loaded.right.is_empty());
        assert_eq!(
            Layout::from_settings(Some(&ReadingBar::default())).tray(),
            Item::ALL
        );
    }

    pub(in crate::pdf::window::reading_bar) fn custom_layouts() -> [Layout; 4] {
        let standard = Layout::standard();
        [
            Layout {
                left: standard.left.clone(),
                right: standard
                    .right
                    .iter()
                    .copied()
                    .chain(standard.tray())
                    .collect(),
            },
            Layout {
                left: vec![],
                right: standard.right.clone(),
            },
            Layout {
                left: standard.left.clone(),
                right: vec![],
            },
            Layout {
                left: vec![Bookmark, ZoomIn, AddNote],
                right: vec![ZoomOut, RotateLeft, Undo, Redo, OnePage, TwoPages],
            },
        ]
    }

    #[test]
    fn narrow_bars_hide_in_order_and_keep_more() {
        for layout in custom_layouts() {
            let order: Vec<_> = HIDE_ORDER
                .into_iter()
                .filter(|&item| layout.location(item).is_some())
                .collect();
            let mut last = 0;
            for width in (114..=1728).rev() {
                let width = width as f32;
                let fit = OrdinaryBar::fit(width, false, BarScale::Windowed, 720., 58., &layout);
                assert_eq!(fit.hidden, order[..fit.hidden.len()]);
                // One tool at a time, except Back and Forward, which go
                // into ⋯ together.
                let pair = order.get(last) == Some(&Back) && order.get(last + 1) == Some(&Forward);
                let step = if pair { 2 } else { 1 };
                assert!(
                    (last..=last + step).contains(&fit.hidden.len()),
                    "{width}: {layout:?}"
                );
                assert!(
                    !(fit.hidden.contains(&Back) && !fit.hidden.contains(&Forward))
                        || order.last() != Some(&Forward),
                    "{width}: Forward stayed without Back: {layout:?}"
                );
                let right = place_zones(&fit, &layout, BarScale::Windowed);
                let more_left = right
                    .right
                    .last()
                    .map_or(right.right_start, |p| p.start + p.width);
                // Iced may shorten the padded hit area at its minimum
                // width. The More ink still has room after the other tools.
                assert!(
                    more_left + Glyph::More.width_at(BarScale::Windowed) <= width - fit.trailing,
                    "{width}: {layout:?}"
                );
                assert!(!fit.hidden.iter().any(|item| item.glyph() == Glyph::More));
                if fit.search_width == 0. {
                    assert!(fit.hidden.len() >= order.len().saturating_sub(3));
                }
                last = fit.hidden.len();
            }
            assert_eq!(last, order.len());
        }
    }

    #[test]
    fn full_layout_tray_settings_keyboard_and_overflow_behave_cleanly() {
        let standard = FullLayout::standard();
        assert!(standard.is_standard());
        assert!(standard.to_settings().is_none());
        assert_eq!(
            standard.tray(),
            [Laser],
            "standard full-screen tray must hold only Laser Pointer"
        );

        // Lenient settings drop unknown keys, duplicates, and one-page / two-pages.
        let loaded = FullLayout::from_settings(Some(&FullScreenBar {
            left: vec!["sidebar".into(), "one-page".into(), "bogus".into()],
            middle: vec!["sidebar".into(), "two-pages".into(), "add-note".into()],
            right: vec!["laser".into(), "mark-up".into()],
        }));
        assert_eq!(loaded.left, [Sidebar]);
        assert_eq!(loaded.middle, [AddNote]);
        assert_eq!(loaded.right, [Laser, MarkUp]);
        assert!(!loaded.tray().contains(&OnePage));
        assert!(!loaded.tray().contains(&TwoPages));

        // Keyboard stepping crosses Left <-> Middle <-> Right and Delete removes to tray.
        let mut state = Customizing {
            target: TargetBar::FullScreen,
            selected: Some(ZoomOut),
            ..Default::default()
        };
        let moved_left = state
            .key_full(&Key::Named(Named::ArrowLeft), &standard)
            .unwrap();
        assert_eq!(moved_left.left.last(), Some(&ZoomOut));
        let back_mid = state
            .key_full(&Key::Named(Named::ArrowRight), &moved_left)
            .unwrap();
        assert_eq!(back_mid.middle.first(), Some(&ZoomOut));
        state.selected = Some(Redo);
        let moved_right = state
            .key_full(&Key::Named(Named::ArrowRight), &standard)
            .unwrap();
        assert_eq!(moved_right.right.first(), Some(&Redo));
        let removed = state
            .key_full(&Key::Named(Named::Backspace), &moved_right)
            .unwrap();
        assert!(removed.tray().contains(&Redo));

        // Overflow: adding Laser on top of standard at the narrowest expanded width
        // hides overflow tools in HIDE_ORDER rather than dropping back to the narrow bar.
        let scale = BarScale::Windowed;
        let first_wide = (1000..1450)
            .find(|&w| fullscreen::can_expand(w as f32, 100., scale))
            .unwrap() as f32;
        let mut crowded = standard.clone();
        crowded.right.push(Laser);
        let fit = fullscreen::fit_layout(first_wide, "", 100., scale, &crowded, &[])
            .expect("adding tools above standard threshold must stay in wide full screen");
        assert!(
            !fit.hidden.is_empty(),
            "crowded layout at narrowest expanded width should hide overflow items into More"
        );
    }
}
