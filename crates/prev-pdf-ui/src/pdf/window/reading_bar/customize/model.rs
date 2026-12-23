use super::*;

macro_rules! items {
    ($($item:ident => ($key:literal, $glyph:ident, $label:literal)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub(crate) enum Item { $($item),+, Markup(MarkupItem) }

        impl Item {
            pub const ALL: [Self; 21] = [$(Self::$item),+];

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
                    Self::Markup(item) => crate::pdf::window::markup_ui::capsules::label(item),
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
    Split => ("split", Split, "toolbar-item-split"),
    Laser => ("laser", Laser, "toolbar-item-laser"),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarLayout<const WIDE: bool> {
    pub(in crate::pdf::window::reading_bar) left: Vec<Item>,
    pub(in crate::pdf::window::reading_bar) middle: Vec<Item>,
    pub(in crate::pdf::window::reading_bar) right: Vec<Item>,
}

/// Keep the two saved layouts independent. Only the expanded bar has a
/// middle zone and permanent page-layout and pointer selectors.
pub type Layout = BarLayout<false>;
pub type FullLayout = BarLayout<true>;

impl<const WIDE: bool> BarLayout<WIDE> {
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
        let item = |g| Item::ALL.into_iter().find(|i| i.glyph() == g).unwrap();
        if WIDE {
            Self {
                left: Self::DEFAULT_LEFT.to_vec(),
                middle: Self::DEFAULT_MIDDLE.to_vec(),
                right: Self::DEFAULT_RIGHT.to_vec(),
            }
        } else {
            Self {
                left: LEFT.into_iter().map(item).collect(),
                middle: Vec::new(),
                right: RIGHT[..7].iter().copied().map(item).collect(),
            }
        }
    }

    pub fn is_standard(&self) -> bool {
        if WIDE {
            self.left == Self::DEFAULT_LEFT
                && self.middle == Self::DEFAULT_MIDDLE
                && self.right == Self::DEFAULT_RIGHT
        } else {
            *self == Self::standard()
        }
    }

    /// Markup tools hide first. Keep active temporary controls available
    /// ahead of idle reading buttons, including on customized bars.
    pub(in crate::pdf::window::reading_bar) fn hide_order(&self, keep: &[Item]) -> Vec<Item> {
        let mut order: Vec<_> = self
            .tools()
            .filter(|item| matches!(item, Item::Markup(_)))
            .chain(
                HIDE_ORDER
                    .into_iter()
                    .filter(|&item| self.location(item).is_some()),
            )
            .collect();
        if !keep.is_empty() {
            order.sort_by_key(|item| keep.contains(item));
        }
        order
    }

    fn accepts(item: Item) -> bool {
        !WIDE || !matches!(item, Item::OnePage | Item::TwoPages)
    }

    #[cfg(test)]
    pub(in crate::pdf::window::reading_bar) fn tray(&self) -> Vec<Item> {
        Item::ALL
            .into_iter()
            .filter(|&item| Self::accepts(item) && self.location(item).is_none())
            .collect()
    }

    fn parse(left: &[String], middle: &[String], right: &[String]) -> Self {
        let mut seen = Vec::new();
        let mut parse = |keys: &[String]| {
            keys.iter()
                .filter_map(|key| Item::from_key(key))
                .filter(|item| Self::accepts(*item))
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
            left: parse(left),
            middle: parse(middle),
            right: parse(right),
        }
    }

    pub(in crate::pdf::window::reading_bar) fn zone(&self, zone: Zone) -> &[Item] {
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

    pub(in crate::pdf::window::reading_bar) fn location(
        &self,
        item: Item,
    ) -> Option<(Zone, usize)> {
        [Zone::Left, Zone::Middle, Zone::Right]
            .into_iter()
            .find_map(|zone| {
                self.zone(zone)
                    .iter()
                    .position(|&at| at == item)
                    .map(|index| (zone, index))
            })
    }

    pub(in crate::pdf::window::reading_bar) fn tools(&self) -> impl Iterator<Item = Item> + '_ {
        self.left
            .iter()
            .chain(&self.middle)
            .chain(&self.right)
            .copied()
    }

    pub(in crate::pdf::window::reading_bar) fn apply(
        &self,
        item: Item,
        target: Target,
    ) -> Option<Self> {
        if target == Target::Nowhere || !Self::accepts(item) {
            return None;
        }
        let mut changed = self.clone();
        let source = self.location(item);
        if let Some((zone, index)) = source {
            changed.zone_mut(zone).remove(index);
        }
        if let Target::Gap(gap) = target {
            if gap.zone == Zone::Middle && !WIDE {
                return None;
            }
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

impl Layout {
    pub fn from_settings(saved: Option<&ReadingBar>) -> Self {
        saved.map_or_else(Self::standard, |s| Self::parse(&s.left, &[], &s.right))
    }

    pub fn to_settings(&self) -> Option<ReadingBar> {
        (!self.is_standard()).then(|| ReadingBar {
            left: self.left.iter().map(|item| item.key()).collect(),
            right: self.right.iter().map(|item| item.key()).collect(),
        })
    }
}

impl FullLayout {
    pub fn from_settings(saved: Option<&FullScreenBar>) -> Self {
        saved.map_or_else(Self::standard, |s| {
            Self::parse(&s.left, &s.middle, &s.right)
        })
    }

    pub fn to_settings(&self) -> Option<FullScreenBar> {
        (!self.is_standard()).then(|| FullScreenBar {
            left: self.left.iter().map(|item| item.key()).collect(),
            middle: self.middle.iter().map(|item| item.key()).collect(),
            right: self.right.iter().map(|item| item.key()).collect(),
        })
    }
}
