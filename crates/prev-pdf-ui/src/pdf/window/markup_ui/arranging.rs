//! The existing marking strip and a shared, scrollable catalog for both rows.
//! The visible cards and their hit rectangles come from the same layout.

mod cards;
mod sheet;

use cards::{
    attached_sheet, card_container, default_set_well, section_heading, setting_card, sheet_footer,
    sheet_header,
};

use super::super::reading_bar::customize::{
    Customize, Geometry, Item as Action, Target, TargetBar,
};
use super::favorites::{self, FavoriteEvent};
use iced::widget::{Column, Row, button, container, responsive, space, stack, text};
use iced::{Alignment, Point, Rectangle, Shadow, Size, Vector, mouse};
use prev_store::settings::Favorite;
use prev_store::settings::{MarkupBar, MarkupItem as Item};

use super::marking_row::Mark;
use super::{capsules, *};

pub(in crate::pdf::window) const HEIGHT: f32 = 40.0;
pub(super) const START: f32 = 8.0;
pub(super) const MORE_WIDTH: f32 = 35.0;
/// Cursor, Hand and their rule lead the row at every width.
pub(in crate::pdf::window) const LEAD: f32 = 68.0;

/// Where the markup row's tools start when they span `span` points in a
/// window `width` points wide: centred in the window, but never past the last
/// start `Fit` allows, which keeps `MORE_WIDTH` clear for More at the right
/// edge, and never before `START`.
pub(super) fn centred_start(width: f32, span: f32) -> f32 {
    ((width - span) / 2.)
        .min(width - START - MORE_WIDTH - span)
        .max(START)
}
const SHEET_MAX_WIDTH: f32 = 920.0;
const SHEET_MARGIN_X: f32 = 12.0;
const PAD_X: f32 = 20.0;
const HEADER_H: f32 = 58.0;
const FOOTER_H: f32 = 50.0;
const SECTION_TOP: f32 = 12.0;
const SECTION_HEADING_H: f32 = 18.0;
const SECTION_GAP: f32 = 8.0;
const TOOL_CARD_H: f32 = 54.0;
const READING_H: f32 = 48.0;
const FAVORITE_H: f32 = 38.0;
const EDIT_W: f32 = 50.0;
const SETTING_CARD_H: f32 = 68.0;
const CARD_GAP: f32 = 8.0;
const GROUP_CAPTION_H: f32 = 16.0;
const GROUP_CAPTION_GAP: f32 = 5.0;
const GROUP_GAP_X: f32 = 18.0;
const GROUP_GAP_Y: f32 = 12.0;
const DEFAULT_RULE_TOP: f32 = 14.0;
const DEFAULT_CAPTION_TOP: f32 = 10.0;
const DEFAULT_CAPTION_H: f32 = 16.0;
const DEFAULT_WELL_GAP: f32 = 6.0;
const DEFAULT_WELL_H: f32 = 42.0;
const BODY_BOTTOM_PAD: f32 = 14.0;

const SETTING_GROUPS: [(Item, &[Item]); 6] = [
    (Item::Pen, &[Item::PenColor, Item::PenThickness]),
    (Item::Eraser, &[Item::EraserMode]),
    (
        Item::Highlight,
        &[Item::HighlightColor, Item::HighlightStyle],
    ),
    (Item::Text, &[Item::TextColor, Item::TextSize]),
    (Item::Note, &[Item::NoteColor]),
    (Item::Redact, &[Item::RedactFill]),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Slot {
    pub item: Item,
    index: usize,
    pub x: f32,
    pub width: f32,
    pub compact: bool,
    pub docked: bool,
}

#[derive(Debug)]
pub(super) struct Fit {
    pub slots: Vec<Slot>,
    pub hidden: Vec<Item>,
    pub named: bool,
}

impl Fit {
    /// Width of the row, from Cursor's left edge to the last tool's right edge.
    pub fn span(&self) -> f32 {
        self.slots
            .last()
            .map_or(LEAD, |slot| slot.x + slot.width - START)
    }

    pub fn new(layout: &MarkupBar, width: f32) -> Self {
        let mut slots: Vec<_> = layout
            .items
            .iter()
            .copied()
            .enumerate()
            .map(|(index, item)| Slot {
                item,
                index,
                x: 0.0,
                width: 0.0,
                compact: false,
                docked: false,
            })
            .collect();
        let measure = |slots: &mut [Slot], named: bool| {
            let mut x = START + LEAD;
            let mut group = None;
            for (position, slot) in slots.iter_mut().enumerate() {
                let parent = slot.item.parent();
                slot.docked = parent.is_some() && parent == group;
                if !slot.docked {
                    group = parent.is_none().then_some(slot.item);
                }
                if position > 0 {
                    x += if slot.docked { 1.0 } else { 2.0 };
                }
                slot.width = if parent.is_some() {
                    capsules::width(slot.item, slot.compact, slot.docked)
                } else {
                    capsules::tool_pill_width(slot.item, named)
                };
                slot.x = x;
                x += slot.width;
            }
            x + MORE_WIDTH + START <= width
        };
        let mut named = true;
        let mut hidden = Vec::new();
        if !measure(&mut slots, named) {
            named = false;
            let mut fits = measure(&mut slots, named);
            for index in (0..slots.len()).rev() {
                if fits {
                    break;
                }
                if slots[index].item.parent().is_some() {
                    slots[index].compact = true;
                    fits = measure(&mut slots, named);
                }
            }
            /// Fixed narrow-width hiding order for Markup tools:
            /// least-essential tools hide first regardless of saved bar position
            /// so Note survives narrow widths even when placed at the end.
            const TOOL_HIDE_ORDER: [Item; 8] = [
                Item::Redact,
                Item::Sign,
                Item::Shape,
                Item::Text,
                Item::Eraser,
                Item::Highlight,
                Item::Note,
                Item::Pen,
            ];
            while !fits && !slots.is_empty() {
                let index = slots
                    .iter()
                    .rposition(|slot| slot.item.parent().is_some())
                    .or_else(|| {
                        TOOL_HIDE_ORDER
                            .iter()
                            .find_map(|target| slots.iter().position(|slot| slot.item == *target))
                    })
                    .unwrap_or(slots.len() - 1);
                hidden.push(slots.remove(index).item);
                fits = measure(&mut slots, named);
            }
        }
        // More displays overflow in the same order as the saved strip.
        hidden.sort_by_key(|item| layout.items.iter().position(|entry| entry == item));
        Self {
            slots,
            hidden,
            named,
        }
    }
}

/// Compatibility for automation that already opens the markup catalog.
/// Both messages use the same state and view as Customize Toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Open,
    Done,
}

/// Pure single-source-of-truth geometry for one card in the catalog body.
#[derive(Clone, Copy, Debug)]
struct CardBox {
    item: Item,
    /// Coordinates relative to the sheet's scrollable body origin `(sheet_x + PAD_X, body_top)`.
    rect: Rectangle,
}

/// Pure geometry for one parent-tool group in the Tool Settings section.
#[derive(Clone, Debug)]
struct GroupBox {
    tool: Item,
    rows: Vec<Vec<CardBox>>,
    width: f32,
}

/// Single geometry model shared by rendering AND hit-testing of the attached sheet.
#[derive(Debug)]
pub(in crate::pdf::window) struct SheetLayout {
    sheet_rect: Rectangle,
    body_rect: Rectangle,
    reading_rows: Vec<Vec<CardBox>>,
    favorite_rows: Vec<Vec<CardBox>>,
    inner_width: f32,
    tool_rows: Vec<Vec<CardBox>>,
    setting_rows: Vec<Vec<GroupBox>>,
    cards: Vec<CardBox>,
    body_content_height: f32,
    default_well_y: f32,
    scroll_y: f32,
}

/// Flows fixed-height items left-to-right into wrapped rows. Used for BOTH rendering
/// and hit-testing so cards and drop targets can never disagree.
fn flow_items(
    items: &[(Item, f32)],
    available: f32,
    origin_x: f32,
    origin_y: f32,
    card_height: f32,
    gap_x: f32,
    gap_y: f32,
) -> (Vec<Vec<CardBox>>, f32, f32) {
    let mut rows: Vec<Vec<CardBox>> = Vec::new();
    let mut current: Vec<CardBox> = Vec::new();
    let mut x = 0.0f32;
    let mut y = origin_y;
    let mut max_row_w = 0.0f32;
    for &(item, raw_w) in items {
        let w = raw_w.min(available);
        if !current.is_empty() && x + gap_x + w > available + 0.5 {
            max_row_w = max_row_w.max(x);
            rows.push(std::mem::take(&mut current));
            x = 0.0;
            y += card_height + gap_y;
        }
        let card_x = if current.is_empty() { 0.0 } else { x + gap_x };
        current.push(CardBox {
            item,
            rect: Rectangle::new(Point::new(origin_x + card_x, y), Size::new(w, card_height)),
        });
        x = card_x + w;
    }
    if !current.is_empty() {
        max_row_w = max_row_w.max(x);
        rows.push(current);
    }
    let total_h = if rows.is_empty() {
        0.0
    } else {
        rows.len() as f32 * card_height + (rows.len() - 1) as f32 * gap_y
    };
    (rows, max_row_w, total_h)
}

impl SheetLayout {
    pub(in crate::pdf::window) fn compute(
        size: Size,
        scroll_y: f32,
        target: TargetBar,
        favorites: &[Favorite],
    ) -> Self {
        let sheet_w = (size.width - 2.0 * SHEET_MARGIN_X).clamp(260.0, SHEET_MAX_WIDTH);
        let sheet_x = ((size.width - sheet_w) / 2.0).max(0.0).floor();
        let inner_width = (sheet_w - 2.0 * PAD_X).max(200.0);

        let flow = |specs: &[(Item, f32)], y: f32, h: f32| {
            flow_items(specs, inner_width, 0.0, y, h, CARD_GAP, CARD_GAP)
        };
        let tool_specs: Vec<(Item, f32)> = Item::TOOLS
            .into_iter()
            .map(|item| (item, capsules::tool_pill_width(item, true) + 26.0))
            .collect();
        let first_y = SECTION_TOP + SECTION_HEADING_H + SECTION_GAP;
        let fav_specs: Vec<_> = favorites
            .iter()
            .map(|f| {
                (
                    Item::Favorite(f.id),
                    (ui::font::measure(&f.name, Type::LabelSmall).ceil() + 110.).clamp(158., 240.),
                )
            })
            .collect();
        let (favorite_rows, _, favorite_h) = flow(&fav_specs, first_y, FAVORITE_H);
        let tools_cards_y = first_y
            + if favorites.is_empty() {
                0.
            } else {
                favorite_h + 14. + SECTION_HEADING_H + SECTION_GAP
            };
        let (tool_rows, _, tools_h) = flow(&tool_specs, tools_cards_y, TOOL_CARD_H);

        let mut cards: Vec<_> = favorite_rows
            .iter()
            .flatten()
            .copied()
            .map(|mut card| {
                card.rect.width -= EDIT_W;
                card
            })
            .collect();
        cards.extend(tool_rows.iter().flatten().copied());
        let reading_y = tools_cards_y + tools_h + 14. + SECTION_HEADING_H + SECTION_GAP;
        let reading_specs: Vec<_> = Action::ALL
            .into_iter()
            .filter(|item| {
                target == TargetBar::Window || !matches!(item, Action::OnePage | Action::TwoPages)
            })
            .map(|item| {
                (
                    item.on_strip(),
                    (ui::font::measure(&item.label(), Type::LabelSmall).ceil() + 24.).max(72.),
                )
            })
            .collect();
        let (reading_rows, _, reading_h) = flow(&reading_specs, reading_y, READING_H);
        cards.extend(reading_rows.iter().flatten().copied());
        let groups_y_start = reading_y + reading_h + 14. + SECTION_HEADING_H + SECTION_GAP;

        // First measure each tool's setting group so groups flow and wrap as whole units.
        type MeasuredGroup = (Item, Vec<(Item, f32)>, f32, f32);
        let measured_groups: Vec<MeasuredGroup> = SETTING_GROUPS
            .iter()
            .map(|&(tool, settings)| {
                let specs: Vec<(Item, f32)> = settings
                    .iter()
                    .map(|&item| {
                        (
                            item,
                            (capsules::width(item, false, false) + 20.0).max(106.0),
                        )
                    })
                    .collect();
                let (_, gw, gh) = flow(&specs, 0.0, SETTING_CARD_H);
                (
                    tool,
                    specs,
                    gw.max(106.0),
                    GROUP_CAPTION_H + GROUP_CAPTION_GAP + gh,
                )
            })
            .collect();

        let mut setting_rows: Vec<Vec<GroupBox>> = Vec::new();
        let mut cur_row: Vec<GroupBox> = Vec::new();
        let mut gx = 0.0f32;
        let mut gy = groups_y_start;
        let mut cur_row_h = 0.0f32;

        for (tool, specs, gw, gh) in measured_groups {
            if !cur_row.is_empty() && gx + GROUP_GAP_X + gw > inner_width + 0.5 {
                setting_rows.push(std::mem::take(&mut cur_row));
                gx = 0.0;
                gy += cur_row_h + GROUP_GAP_Y;
                cur_row_h = 0.0;
            }
            let origin_x = if cur_row.is_empty() {
                0.0
            } else {
                gx + GROUP_GAP_X
            };
            let (rows, _, _) = flow_items(
                &specs,
                inner_width,
                origin_x,
                gy + GROUP_CAPTION_H + GROUP_CAPTION_GAP,
                SETTING_CARD_H,
                CARD_GAP,
                CARD_GAP,
            );
            for row in &rows {
                cards.extend(row.iter().copied());
            }
            cur_row.push(GroupBox {
                tool,
                rows,
                width: gw,
            });
            gx = origin_x + gw;
            cur_row_h = cur_row_h.max(gh);
        }
        if !cur_row.is_empty() {
            setting_rows.push(cur_row);
            gy += cur_row_h;
        }

        let default_well_y = gy
            + DEFAULT_RULE_TOP
            + 1.0
            + DEFAULT_CAPTION_TOP
            + DEFAULT_CAPTION_H
            + DEFAULT_WELL_GAP;
        let body_content_height = default_well_y + DEFAULT_WELL_H + BODY_BOTTOM_PAD;
        let max_sheet_h = (size.height - HEIGHT - 8.).clamp(HEADER_H + FOOTER_H + 38., 610.);
        let sheet_h = (HEADER_H + 2.0 + body_content_height + FOOTER_H).min(max_sheet_h);
        let body_view_h = (sheet_h - HEADER_H - FOOTER_H - 2.0).max(36.);
        let max_scroll = (body_content_height - body_view_h).max(0.0);
        let scroll_y = scroll_y.clamp(0.0, max_scroll);

        let sheet_rect = Rectangle::new(Point::new(sheet_x, HEIGHT), Size::new(sheet_w, sheet_h));
        let body_rect = Rectangle::new(
            Point::new(sheet_x, HEIGHT + HEADER_H + 1.0),
            Size::new(sheet_w, body_view_h),
        );

        Self {
            sheet_rect,
            body_rect,
            reading_rows,
            favorite_rows,
            inner_width,
            tool_rows,
            setting_rows,
            cards,
            body_content_height,
            default_well_y,
            scroll_y,
        }
    }

    /// Keep the keyboard focus ring above the scroll view's edge fade.
    pub(in crate::pdf::window) fn reveal(&self, item: Item) -> Option<f32> {
        let rect = self.cards.iter().find(|card| card.item == item)?.rect;
        let margin = 12.;
        let top = rect.y - margin;
        let bottom = rect.y + rect.height + margin - self.body_rect.height;
        let offset = if top < self.scroll_y {
            top
        } else if bottom > self.scroll_y {
            bottom
        } else {
            return None;
        };
        let y = offset.clamp(
            0.,
            (self.body_content_height - self.body_rect.height).max(0.),
        );
        (y != self.scroll_y).then_some(y)
    }

    fn screen_rect(&self, local: Rectangle) -> Rectangle {
        Rectangle::new(
            Point::new(
                self.sheet_rect.x + PAD_X + local.x,
                self.body_rect.y + local.y - self.scroll_y,
            ),
            local.size(),
        )
    }

    /// Translate exactly once from the markup overlay to the whole column.
    pub(in crate::pdf::window) fn attach(&self, g: &mut Geometry, layout: &MarkupBar) {
        let shift = Vector::new(0., g.bar.height);
        g.tray = self.sheet_rect + shift;
        let defaults = Rectangle::new(
            Point::new(0., self.default_well_y),
            Size::new(self.inner_width, DEFAULT_WELL_H),
        );
        g.defaults = self
            .screen_rect(defaults)
            .intersection(&self.body_rect)
            .map(|r| r + shift);
        let fit = Fit::new(layout, g.bar.width);
        let pad = centred_start(g.bar.width, fit.span()) - START;
        g.strip_count = layout.items.len();
        for slot in fit.slots {
            g.strip_indices.push(slot.index);
            g.strip_tools.push((
                Action::from_strip(slot.item),
                Rectangle::new(
                    Point::new(slot.x + pad, g.bar.height + 4.),
                    Size::new(slot.width, HEIGHT - 8.),
                ),
            ));
        }
        g.tiles.extend(self.cards.iter().filter_map(|card| {
            let rect = self.screen_rect(card.rect).intersection(&self.body_rect)?;
            Some((Action::from_strip(card.item), rect + shift))
        }));
    }

    #[cfg(test)]
    fn hit_card(&self, pos: Point) -> Option<(Item, Rectangle)> {
        if !self.body_rect.contains(pos) {
            return None;
        }
        for card in &self.cards {
            let r = self.screen_rect(card.rect);
            if r.contains(pos) {
                return Some((card.item, r));
            }
        }
        None
    }
}

pub(in crate::pdf::window) fn dropped(
    layout: &MarkupBar,
    item: Item,
    target: Option<usize>,
) -> MarkupBar {
    let mut updated = layout.clone();
    let old = updated.items.iter().position(|&entry| entry == item);
    if let Some(index) = old {
        updated.items.remove(index);
    }
    if let Some(index) = target {
        let index = index - usize::from(old.is_some_and(|old| old < index));
        updated.items.insert(index.min(updated.items.len()), item);
    }
    updated
}

pub(in crate::pdf::window) fn click_destination(layout: &MarkupBar, item: Item) -> usize {
    let Some(parent) = item.parent() else {
        return layout.items.len();
    };
    let Some(index) = layout.items.iter().position(|&entry| entry == parent) else {
        return layout.items.len();
    };
    let docked = layout.items[index + 1..]
        .iter()
        .take_while(|setting| setting.parent() == Some(parent))
        .count();
    index + 1 + docked
}

pub(in crate::pdf::window) fn editor_rect(size: Size) -> Rectangle {
    let width = (size.width - 2. * SHEET_MARGIN_X).clamp(260., 564.);
    let height = (size.height - HEIGHT - 8.).clamp(140., 460.);
    Rectangle::new(
        Point::new((size.width - width) / 2., HEIGHT),
        Size::new(width, height),
    )
}

#[cfg(test)]
mod tests;
