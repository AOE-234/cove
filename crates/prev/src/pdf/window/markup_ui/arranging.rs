//! The markup strip has a single ordered row. One shared geometry calculation
//! (`Fit` + `SheetLayout`) serves both visible layout and pointer hit-testing,
//! so drops always land exactly where the strip and sheet say they will.
use iced::keyboard::{Key, key::Named};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, Row, button, container, responsive, scrollable, space, stack, text};
use iced::{Alignment, Point, Rectangle, Renderer, Shadow, Size, Vector, mouse};
use prev_store::settings::{MarkupBar, MarkupItem as Item};

use super::marking_row::Mark;
use super::{capsules, *};

pub(super) const HEIGHT: f32 = 40.0;
pub(super) const START: f32 = 8.0;
pub(super) const MORE_WIDTH: f32 = 35.0;

/// Where the markup row's tools start when they span `span` points in a
/// window `width` points wide: centred in the window, but never past the last
/// start `Fit` allows, which keeps `MORE_WIDTH` clear for More at the right
/// edge, and never before `START` (wish #146).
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
    /// Width of the tools on the row, from the first one's left edge to the
    /// last one's right edge.
    pub fn span(&self) -> f32 {
        self.slots
            .last()
            .map_or(0., |slot| slot.x + slot.width - START)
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
            let mut x = START;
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
            /// Fixed narrow-width hiding order for Markup tools (Wish #127):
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Open,
    Done,
    Reset,
    Scroll(f32),
    Press { pos: Point, size: Size },
    Move { pos: Point, size: Size },
    Release { pos: Point, size: Size },
    Cancel,
}

#[derive(Debug, Default)]
pub struct Arranging {
    drag: Option<Drag>,
    selected: Option<Item>,
    scroll_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragSource {
    Item { item: Item, from_bar: bool },
    DefaultSet,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    source: DragSource,
    start: Point,
    position: Point,
    started: bool,
    ghost_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Gap(usize),
    Sheet,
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
struct SheetLayout {
    sheet_rect: Rectangle,
    body_rect: Rectangle,
    footer_top: f32,
    inner_width: f32,
    tool_rows: Vec<Vec<CardBox>>,
    setting_rows: Vec<Vec<GroupBox>>,
    cards: Vec<CardBox>,
    default_well_local: Rectangle,
    body_content_height: f32,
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
    fn compute(size: Size, scroll_y: f32) -> Self {
        let sheet_w = (size.width - 2.0 * SHEET_MARGIN_X)
            .min(SHEET_MAX_WIDTH)
            .max(260.0);
        let sheet_x = ((size.width - sheet_w) / 2.0).max(0.0).floor();
        let inner_width = (sheet_w - 2.0 * PAD_X).max(200.0);

        let tool_specs: Vec<(Item, f32)> = Item::TOOLS
            .into_iter()
            .map(|item| (item, capsules::tool_pill_width(item, true) + 26.0))
            .collect();
        let tools_cards_y = SECTION_TOP + SECTION_HEADING_H + SECTION_GAP;
        let (tool_rows, _, tools_h) = flow_items(
            &tool_specs,
            inner_width,
            0.0,
            tools_cards_y,
            TOOL_CARD_H,
            CARD_GAP,
            CARD_GAP,
        );

        let mut cards = Vec::with_capacity(Item::TOOLS.len() + Item::SETTINGS.len());
        for row in &tool_rows {
            cards.extend(row.iter().copied());
        }

        let settings_top = tools_cards_y + tools_h + 14.0;
        let groups_y_start = settings_top + SECTION_HEADING_H + SECTION_GAP;

        // First measure each tool's setting group so groups flow and wrap as whole units.
        let mut measured_groups: Vec<(Item, Vec<(Item, f32)>, f32, f32)> = Vec::new();
        for &(tool, settings) in &SETTING_GROUPS {
            let specs: Vec<(Item, f32)> = settings
                .iter()
                .map(|&item| (item, (capsules::width(item, false, false) + 20.0).max(106.0)))
                .collect();
            let (_, gw, gh) = flow_items(
                &specs,
                inner_width,
                0.0,
                0.0,
                SETTING_CARD_H,
                CARD_GAP,
                CARD_GAP,
            );
            measured_groups.push((
                tool,
                specs,
                gw.max(106.0),
                GROUP_CAPTION_H + GROUP_CAPTION_GAP + gh,
            ));
        }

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
        let default_well_local = Rectangle::new(
            Point::new(0.0, default_well_y),
            Size::new(inner_width, DEFAULT_WELL_H),
        );
        let body_content_height = default_well_y + DEFAULT_WELL_H + BODY_BOTTOM_PAD;

        let max_sheet_h =
            ((size.height - HEIGHT - 20.0).min(610.0)).max(HEADER_H + FOOTER_H + 102.0);
        let sheet_h = (HEADER_H + 2.0 + body_content_height + FOOTER_H).min(max_sheet_h);
        let body_view_h = (sheet_h - HEADER_H - FOOTER_H - 2.0).max(60.0);
        let max_scroll = (body_content_height - body_view_h).max(0.0);
        let scroll_y = scroll_y.clamp(0.0, max_scroll);

        let sheet_rect = Rectangle::new(Point::new(sheet_x, HEIGHT), Size::new(sheet_w, sheet_h));
        let body_rect = Rectangle::new(
            Point::new(sheet_x, HEIGHT + HEADER_H + 1.0),
            Size::new(sheet_w, body_view_h),
        );
        let footer_top = HEIGHT + sheet_h - FOOTER_H;

        Self {
            sheet_rect,
            body_rect,
            footer_top,
            inner_width,
            tool_rows,
            setting_rows,
            cards,
            default_well_local,
            body_content_height,
            scroll_y,
        }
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

    fn hit_default_well(&self, pos: Point) -> Option<Rectangle> {
        if !self.body_rect.contains(pos) {
            return None;
        }
        let r = self.screen_rect(self.default_well_local);
        r.contains(pos).then_some(r)
    }

    fn in_footer(&self, pos: Point) -> bool {
        self.sheet_rect.contains(pos) && pos.y >= self.footer_top
    }
}

fn bar_hit(fit: &Fit, pos: Point) -> Option<Slot> {
    if !(0.0..HEIGHT).contains(&pos.y) {
        return None;
    }
    fit.slots
        .iter()
        .copied()
        .find(|slot| (slot.x..slot.x + slot.width).contains(&pos.x))
}

/// Computes the drop target, magnetically snapping a dragged tool setting right
/// beside its parent tool when hovered over or within 22 pt of that parent's
/// capsule so combining tool + setting feels seamless and intuitive.
fn magnetic_target(
    fit: &Fit,
    sheet: &SheetLayout,
    width: f32,
    pos: Point,
    count: usize,
    dragging: Option<Item>,
) -> (Option<Target>, Option<(f32, f32)>) {
    if (0.0..width).contains(&pos.x) && (0.0..HEIGHT + 10.0).contains(&pos.y) {
        if let Some(item) = dragging
            && let Some(parent) = item.parent()
            && let Some(parent_pos) = fit.slots.iter().position(|slot| slot.item == parent)
        {
            let mut end_pos = parent_pos;
            while end_pos + 1 < fit.slots.len() && fit.slots[end_pos + 1].docked {
                end_pos += 1;
            }
            let group_left = fit.slots[parent_pos].x;
            let group_right = fit.slots[end_pos].x + fit.slots[end_pos].width;
            // Magnetic zone covers the parent tool + its docked group +/- 18 pt.
            if pos.x >= group_left - 18.0 && pos.x <= group_right + 18.0 {
                let dock_gap = fit.slots[end_pos].index + 1;
                return (Some(Target::Gap(dock_gap)), Some((group_left, group_right)));
            }
        }
        let gap = fit
            .slots
            .iter()
            .find(|slot| pos.x < slot.x + slot.width / 2.0)
            .map_or(count, |slot| slot.index);
        return (Some(Target::Gap(gap)), None);
    }
    if sheet.sheet_rect.contains(pos) {
        return (Some(Target::Sheet), None);
    }
    (None, None)
}

fn target(fit: &Fit, sheet: &SheetLayout, width: f32, pos: Point, count: usize) -> Option<Target> {
    magnetic_target(fit, sheet, width, pos, count, None).0
}

fn dropped(layout: &MarkupBar, item: Item, target: Target) -> MarkupBar {
    let mut updated = layout.clone();
    let old = updated.items.iter().position(|&entry| entry == item);
    if let Some(index) = old {
        updated.items.remove(index);
    }
    if let Target::Gap(index) = target {
        let index = index - usize::from(old.is_some_and(|old| old < index));
        updated.items.insert(index.min(updated.items.len()), item);
    }
    updated
}

fn click_destination(layout: &MarkupBar, item: Item) -> usize {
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

impl PdfWindow {
    pub(in crate::pdf::window) fn arrange_markup(&mut self, event: Change) -> Task<Message> {
        if event == Change::Open {
            self.close_overflow();
            self.menu = None;
            self.customizing = None;
            self.markup_bar = true;
            self.markup_customizing = Some(Arranging::default());
            return self.commit_typing();
        }
        if event == Change::Done {
            self.markup_customizing = None;
            return Task::none();
        }
        let Some(state) = &mut self.markup_customizing else {
            return Task::none();
        };
        let layout = &self.markup_layout;
        let mut changed = None;
        match event {
            Change::Reset => {
                *state = Arranging::default();
                changed = Some(MarkupBar::default());
            }
            Change::Scroll(y) => {
                state.scroll_y = y.max(0.0);
            }
            Change::Cancel => {
                if !state.drag.take().is_some_and(|drag| drag.started) {
                    self.markup_customizing = None;
                }
            }
            Change::Press { pos, size } => {
                let fit = Fit::new(layout, size.width);
                let sheet = SheetLayout::compute(size, state.scroll_y);
                if let Some(slot) = bar_hit(&fit, pos) {
                    state.drag = Some(Drag {
                        source: DragSource::Item {
                            item: slot.item,
                            from_bar: true,
                        },
                        start: pos,
                        position: pos,
                        started: false,
                        ghost_width: slot.width,
                    });
                } else if let Some((item, rect)) = sheet.hit_card(pos) {
                    let ghost_w = if item.parent().is_some() {
                        capsules::width(item, false, false)
                    } else {
                        capsules::tool_pill_width(item, true)
                    };
                    let _ = rect;
                    state.drag = Some(Drag {
                        source: DragSource::Item {
                            item,
                            from_bar: false,
                        },
                        start: pos,
                        position: pos,
                        started: false,
                        ghost_width: ghost_w,
                    });
                } else if let Some(well) = sheet.hit_default_well(pos) {
                    state.drag = Some(Drag {
                        source: DragSource::DefaultSet,
                        start: pos,
                        position: pos,
                        started: false,
                        ghost_width: well.width.min(220.0),
                    });
                }
            }
            Change::Move { pos, .. } => {
                if let Some(drag) = &mut state.drag {
                    drag.position = pos;
                    drag.started |= drag.start.distance(pos) > 4.0;
                }
            }
            Change::Release { pos, size } => {
                if let Some(drag) = state.drag.take() {
                    let fit = Fit::new(layout, size.width);
                    let sheet = SheetLayout::compute(size, state.scroll_y);
                    let moved = drag.started || pos.distance(drag.start) > 4.0;
                    match drag.source {
                        DragSource::DefaultSet => {
                            if moved
                                && matches!(
                                    target(&fit, &sheet, size.width, pos, layout.items.len()),
                                    Some(Target::Gap(_))
                                )
                            {
                                state.selected = None;
                                changed = Some(MarkupBar::default());
                            }
                        }
                        DragSource::Item { item, from_bar } => {
                            if moved {
                                if let Some(to) = magnetic_target(
                                    &fit,
                                    &sheet,
                                    size.width,
                                    pos,
                                    layout.items.len(),
                                    Some(item),
                                )
                                .0
                                {
                                    match to {
                                        Target::Gap(_) => {
                                            state.selected = Some(item);
                                            changed = Some(dropped(layout, item, to));
                                        }
                                        Target::Sheet if from_bar => {
                                            state.selected = None;
                                            changed = Some(dropped(layout, item, Target::Sheet));
                                        }
                                        Target::Sheet => {}
                                    }
                                }
                            } else if !layout.items.contains(&item) {
                                state.selected = Some(item);
                                changed = Some(dropped(
                                    layout,
                                    item,
                                    Target::Gap(click_destination(layout, item)),
                                ));
                            } else {
                                state.selected = Some(item);
                            }
                        }
                    }
                }
            }
            Change::Open | Change::Done => unreachable!(),
        }
        self.persist_markup_layout(changed)
    }

    pub(in crate::pdf::window) fn arrange_markup_key(
        &mut self,
        key: &Key,
    ) -> Option<Task<Message>> {
        let state = self.markup_customizing.as_mut()?;
        if key.as_ref() == Key::Named(Named::Escape) {
            return Some(self.arrange_markup(Change::Cancel));
        }
        if key.as_ref() == Key::Named(Named::Enter) {
            return Some(self.arrange_markup(Change::Done));
        }
        let item = state.selected?;
        let index = self
            .markup_layout
            .items
            .iter()
            .position(|entry| *entry == item)?;
        let to = match key.as_ref() {
            Key::Named(Named::ArrowLeft) if index > 0 => Target::Gap(index - 1),
            Key::Named(Named::ArrowRight) if index + 1 < self.markup_layout.items.len() => {
                Target::Gap(index + 2)
            }
            Key::Named(Named::Backspace | Named::Delete) => {
                state.selected = None;
                Target::Sheet
            }
            _ => return None,
        };
        if state.drag.is_some() {
            return Some(Task::none());
        }
        let layout = dropped(&self.markup_layout, item, to);
        Some(self.persist_markup_layout(Some(layout)))
    }

    fn persist_markup_layout(&mut self, layout: Option<MarkupBar>) -> Task<Message> {
        if let Some(layout) = layout
            && self.markup_layout != layout
        {
            self.markup_layout = layout.clone();
            return Task::done(Message::MarkupBarChanged(layout));
        }
        Task::none()
    }

    pub(in crate::pdf::window) fn arranging_markup<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let state = self.markup_customizing.as_ref().unwrap();
        responsive(move |size| {
            let fit = Fit::new(&self.markup_layout, size.width);
            let sheet = SheetLayout::compute(size, state.scroll_y);
            let active_drag = state.drag.filter(|drag| drag.started);
            let dragging_item = active_drag.and_then(|drag| match drag.source {
                DragSource::Item { item, .. } => Some(item),
                DragSource::DefaultSet => None,
            });
            let (drag_target, _magnetic_span) = active_drag.map_or((None, None), |drag| {
                magnetic_target(
                    &fit,
                    &sheet,
                    size.width,
                    drag.position,
                    self.markup_layout.items.len(),
                    dragging_item,
                )
            });
            let over_strip = matches!(drag_target, Some(Target::Gap(_)));
            let removing_item = active_drag.and_then(|drag| match (drag.source, drag_target) {
                (
                    DragSource::Item {
                        item,
                        from_bar: true,
                    },
                    Some(Target::Sheet),
                ) => Some(item),
                _ => None,
            });

            // 1. Live 40 pt markup strip at the top (y = 0..40)
            let mut strip = Row::new().align_y(Center);
            let mut slot_iter = fit.slots.iter().enumerate().peekable();
            while let Some((index, &slot)) = slot_iter.next() {
                if index > 0 {
                    strip = strip.push(space().width(2.0));
                }
                if slot.item.parent().is_none()
                    && slot_iter.peek().is_some_and(|(_, next)| next.docked)
                {
                    let mut group = Row::new().align_y(Center).spacing(1);
                    let parent_face = capsules::strip_preview(
                        self,
                        slot.item,
                        viewer,
                        fit.named,
                        slot.compact,
                        false,
                        slot.width,
                    );
                    let parent_sel = state.selected == Some(slot.item);
                    group = group.push(
                        iced::widget::mouse_area(container(parent_face).style(move |theme| {
                            container::Style::default().border(
                                iced::border::rounded(8.0)
                                    .width(if parent_sel { 1.75 } else { 0.0 })
                                    .color(bar::accent(theme)),
                            )
                        }))
                        .interaction(mouse::Interaction::Grab),
                    );
                    while slot_iter.peek().is_some_and(|(_, next)| next.docked) {
                        let (_, &docked_slot) = slot_iter.next().unwrap();
                        let dface = capsules::strip_preview(
                            self,
                            docked_slot.item,
                            viewer,
                            fit.named,
                            docked_slot.compact,
                            true,
                            docked_slot.width,
                        );
                        let dsel = state.selected == Some(docked_slot.item);
                        group = group.push(
                            iced::widget::mouse_area(container(dface).style(move |theme| {
                                container::Style::default().border(
                                    iced::border::rounded(8.0)
                                        .width(if dsel { 1.75 } else { 0.0 })
                                        .color(bar::accent(theme)),
                                )
                            }))
                            .interaction(mouse::Interaction::Grab),
                        );
                    }
                    strip = strip.push(
                        container(group)
                            .height(30.0)
                            .align_y(Center)
                            .style(|theme| capsules::outline(theme, 9.0, true)),
                    );
                } else {
                    let face = capsules::strip_preview(
                        self,
                        slot.item,
                        viewer,
                        fit.named,
                        slot.compact,
                        slot.docked,
                        slot.width,
                    );
                    let selected = state.selected == Some(slot.item);
                    let pill = iced::widget::mouse_area(container(face).style(move |theme| {
                        container::Style::default().border(
                            iced::border::rounded(8.5)
                                .width(if selected { 1.75 } else { 0.0 })
                                .color(bar::accent(theme)),
                        )
                    }))
                    .interaction(mouse::Interaction::Grab);
                    strip = strip.push(pill);
                }
            }
            let top = container(strip)
                .width(Fill)
                .height(HEIGHT)
                .padding([0, 8])
                .align_y(Center)
                .style(move |theme| {
                    let mut st = bar::paper(theme);
                    if over_strip {
                        st.background = Some(
                            bar::paper(theme)
                                .background
                                .map_or(bar::accent(theme).scale_alpha(0.08), |_| {
                                    let base = Scheme::of(theme).chrome;
                                    let acc = bar::accent(theme);
                                    Color::from_rgb(
                                        base.r * 0.92 + acc.r * 0.08,
                                        base.g * 0.92 + acc.g * 0.08,
                                        base.b * 0.92 + acc.b * 0.08,
                                    )
                                })
                                .into(),
                        );
                    }
                    st
                });

            // 2. Attached floating sheet body (Tools, Tool settings, Default set well)
            let mut body = Column::new().width(sheet.inner_width);
            body = body.push(space().height(SECTION_TOP));
            body = body.push(section_heading(crate::fl!("markup-section-tools")));
            body = body.push(space().height(SECTION_GAP));

            let mut tools_col = Column::new().spacing(CARD_GAP);
            for row_cards in &sheet.tool_rows {
                let mut row = Row::new().spacing(CARD_GAP).align_y(Center);
                for card in row_cards {
                    let on_bar = self.markup_layout.items.contains(&card.item);
                    let lifted = dragging_item == Some(card.item);
                    row = row.push(tool_card(
                        self,
                        viewer,
                        card.item,
                        card.rect.width,
                        on_bar,
                        lifted,
                    ));
                }
                tools_col = tools_col.push(row);
            }
            body = body.push(tools_col);

            body = body.push(space().height(14.0));
            body = body.push(section_heading(crate::fl!("markup-section-tool-settings")));
            body = body.push(space().height(SECTION_GAP));

            let mut groups_col = Column::new().spacing(GROUP_GAP_Y);
            for group_row in &sheet.setting_rows {
                let mut row = Row::new().spacing(GROUP_GAP_X).align_y(Alignment::Start);
                for group in group_row {
                    let mark = Mark::from_item(group.tool).unwrap();
                    let caption = container(
                        Row::new()
                            .spacing(5)
                            .align_y(Center)
                            .push(
                                container(mark.glyph().image())
                                    .max_width(12.0)
                                    .max_height(12.0),
                            )
                            .push(
                                text(mark.label())
                                    .size(11)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Semibold,
                                        ..ui::font::TEXT
                                    })
                                    .style(|t| text::Style {
                                        color: Some(bar::paper_hint(t)),
                                    }),
                            ),
                    )
                    .height(GROUP_CAPTION_H)
                    .align_y(Center);
                    let mut card_rows_col = Column::new().spacing(CARD_GAP);
                    for card_row in &group.rows {
                        let mut crow = Row::new().spacing(CARD_GAP).align_y(Center);
                        for card in card_row {
                            let on_bar = self.markup_layout.items.contains(&card.item);
                            let lifted = dragging_item == Some(card.item);
                            crow = crow.push(setting_card(
                                self,
                                viewer,
                                card.item,
                                card.rect.width,
                                on_bar,
                                lifted,
                            ));
                        }
                        card_rows_col = card_rows_col.push(crow);
                    }
                    let group_col = Column::new()
                        .width(group.width)
                        .push(caption)
                        .push(space().height(GROUP_CAPTION_GAP))
                        .push(card_rows_col);
                    row = row.push(group_col);
                }
                groups_col = groups_col.push(row);
            }
            body = body.push(groups_col);

            // Default set drag well
            body = body
                .push(space().height(DEFAULT_RULE_TOP))
                .push(super::super::tips::rule())
                .push(space().height(DEFAULT_CAPTION_TOP))
                .push(
                    container(
                        text(crate::fl!("markup-default-set"))
                            .size(11.5)
                            .style(|t| text::Style {
                                color: Some(bar::paper_hint(t)),
                            }),
                    )
                    .height(DEFAULT_CAPTION_H)
                    .align_y(Center),
                )
                .push(space().height(DEFAULT_WELL_GAP))
                .push(default_set_well(viewer, sheet.inner_width))
                .push(space().height(BODY_BOTTOM_PAD));

            let body_padded = container(body).padding([0.0, PAD_X]).width(Fill);
            let body_view: Element<'_, Message> = if sheet.body_content_height
                > sheet.body_rect.height + 1.0
            {
                super::super::reading_scroll::decorate(
                    scrollable(body_padded)
                        .height(sheet.body_rect.height)
                        .width(Fill)
                        .direction(scrollable::Direction::Vertical(
                            scrollable::Scrollbar::new()
                                .width(3)
                                .scroller_width(3)
                                .margin(3),
                        ))
                        .style(|theme, status| {
                            let mut st = style::scrollbar(theme, status);
                            super::super::reading_scroll::transparent(&mut st);
                            st
                        })
                        .on_scroll(|vp| {
                            Message::ArrangeMarkup(Change::Scroll(vp.absolute_offset().y))
                        }),
                    super::super::reading_scroll::Kind::Menu,
                )
            } else {
                container(body_padded)
                    .height(sheet.body_rect.height)
                    .width(Fill)
                    .clip(true)
                    .into()
            };

            let header = sheet_header(
                removing_item,
                !fit.hidden.is_empty(),
                sheet.sheet_rect.width,
            );
            let footer = sheet_footer(self.markup_layout != MarkupBar::default());
            let highlight_remove = removing_item.is_some();

            let sheet_card = container(
                Column::new()
                    .push(header)
                    .push(super::super::tips::rule())
                    .push(body_view)
                    .push(super::super::tips::rule())
                    .push(footer),
            )
            .width(sheet.sheet_rect.width)
            .height(sheet.sheet_rect.height)
            .clip(true)
            .style(move |theme| {
                let dark = theme.extended_palette().is_dark;
                container::Style {
                    background: Some(bar::menu_fill(theme).into()),
                    border: iced::Border {
                        color: if highlight_remove {
                            bar::accent(theme)
                        } else {
                            bar::hairline(theme)
                        },
                        width: if highlight_remove { 1.5 } else { 1.0 },
                        radius: iced::border::Radius {
                            top_left: 0.0,
                            top_right: 0.0,
                            bottom_right: 14.0,
                            bottom_left: 14.0,
                        },
                    },
                    shadow: Shadow {
                        color: Color::BLACK.scale_alpha(if dark { 0.45 } else { 0.18 }),
                        offset: Vector::new(0.0, 10.0),
                        blur_radius: 30.0,
                    },
                    ..Default::default()
                }
            });

            let scrim_and_sheet = container(container(sheet_card).width(Fill).align_x(Center))
                .width(Fill)
                .height(Fill)
                .style(|theme| {
                    let dark = theme.extended_palette().is_dark;
                    container::Style::default().background(Color::BLACK.scale_alpha(if dark {
                        0.30
                    } else {
                        0.09
                    }))
                });

            let input = iced::widget::canvas(Input {
                fit,
                sheet,
                state,
                count: self.markup_layout.items.len(),
            })
            .width(Fill)
            .height(Fill);

            stack![
                iced::widget::column![top, scrim_and_sheet]
                    .width(Fill)
                    .height(Fill),
                input,
            ]
            .width(Fill)
            .height(Fill)
            .into()
        })
        .width(Fill)
        .height(Fill)
        .into()
    }
}

fn section_heading<'a>(label: String) -> Element<'a, Message> {
    container(
        text(label)
            .size(13)
            .font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..ui::font::TEXT
            })
            .style(|theme| text::Style {
                color: Some(bar::title(theme)),
            }),
    )
    .height(SECTION_HEADING_H)
    .align_y(Center)
    .into()
}

fn in_bar_badge<'a>() -> Element<'a, Message> {
    container(
        text("✓")
            .size(9.5)
            .font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..ui::font::TEXT
            })
            .style(|theme| text::Style {
                color: Some(bar::accent_badge(theme).1),
            }),
    )
    .center(16.0)
    .style(|theme| {
        container::Style::default()
            .background(bar::accent_badge(theme).0)
            .border(iced::border::rounded(8.0))
    })
    .into()
}

fn card_container<'a>(
    content: Element<'a, Message>,
    width: f32,
    height: f32,
    on_bar: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let base = container(content)
        .width(width)
        .height(height)
        .center_x(width)
        .center_y(height)
        .style(move |theme| {
            let s = Scheme::of(theme);
            let bg = if lifted {
                Color::TRANSPARENT
            } else if on_bar {
                if s.dark {
                    s.surface_container_low
                } else {
                    s.surface_container
                }
            } else if s.dark {
                s.chrome
            } else {
                s.surface_container_low
            };
            container::Style::default().background(bg).border(
                iced::border::rounded(12.0).width(1.0).color(if lifted {
                    bar::accent(theme).scale_alpha(0.55)
                } else if on_bar {
                    bar::accent(theme).scale_alpha(0.28)
                } else {
                    bar::hairline(theme)
                }),
            )
        });
    let card: Element<'a, Message> = if on_bar && !lifted {
        let badge_layer = container(in_bar_badge())
            .width(width)
            .height(height)
            .padding(iced::Padding {
                top: 5.0,
                right: 5.0,
                bottom: 0.0,
                left: 0.0,
            })
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top);
        stack![base, badge_layer].width(width).height(height).into()
    } else {
        base.into()
    };
    iced::widget::mouse_area(card)
        .interaction(mouse::Interaction::Grab)
        .into()
}

fn tool_card<'a>(
    window: &'a PdfWindow,
    viewer: &'a PdfViewer,
    item: Item,
    width: f32,
    on_bar: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let face = capsules::card_face(window, item, viewer);
    card_container(face, width, TOOL_CARD_H, on_bar, lifted)
}

fn setting_card<'a>(
    window: &'a PdfWindow,
    viewer: &'a PdfViewer,
    item: Item,
    width: f32,
    on_bar: bool,
    lifted: bool,
) -> Element<'a, Message> {
    let face = capsules::card_face(window, item, viewer);
    let label = text(capsules::label(item))
        .size(11)
        .style(move |theme| text::Style {
            color: Some(if on_bar {
                bar::paper_hint(theme)
            } else {
                bar::ink(theme)
            }),
        });
    let content = Column::new()
        .align_x(Center)
        .spacing(6)
        .push(face)
        .push(label);
    card_container(content.into(), width, SETTING_CARD_H, on_bar, lifted)
}

fn default_set_well<'a>(viewer: &'a PdfViewer, inner_width: f32) -> Element<'a, Message> {
    let default_bar = MarkupBar::default();
    let fit = Fit::new(&default_bar, (inner_width - 16.0).max(200.0));
    let mut row = Row::new().spacing(4).align_y(Center);
    for slot in &fit.slots {
        row = row.push(capsules::tool_face(
            slot.item, viewer, fit.named, slot.width,
        ));
    }
    iced::widget::mouse_area(
        container(row)
            .width(inner_width)
            .height(DEFAULT_WELL_H)
            .padding([0, 8])
            .align_y(Center)
            .clip(true)
            .style(|theme| {
                let s = Scheme::of(theme);
                container::Style::default().background(s.tab_well).border(
                    iced::border::rounded(10.0)
                        .width(1.0)
                        .color(bar::hairline(theme)),
                )
            }),
    )
    .interaction(mouse::Interaction::Grab)
    .into()
}

fn sheet_header<'a>(removing: Option<Item>, overflow: bool, width: f32) -> Element<'a, Message> {
    let title = text(crate::fl!("markup-customize-title"))
        .size(15)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::title(theme)),
        });
    let (subtitle_text, accent_sub) = if let Some(item) = removing {
        (
            crate::fl!("markup-customize-drop-remove", item = capsules::label(item)),
            true,
        )
    } else if overflow && width < 760.0 {
        (crate::fl!("markup-customize-overflow"), false)
    } else {
        (crate::fl!("markup-customize-hint"), false)
    };
    let subtitle = text(subtitle_text)
        .size(12)
        .style(move |theme| text::Style {
            color: Some(if accent_sub {
                bar::accent(theme)
            } else {
                bar::paper_hint(theme)
            }),
        });
    container(Column::new().spacing(3).push(title).push(subtitle))
        .width(Fill)
        .height(HEADER_H)
        .padding(iced::Padding {
            top: 12.0,
            right: PAD_X,
            bottom: 10.0,
            left: PAD_X,
        })
        .align_y(Center)
        .into()
}

fn sheet_footer<'a>(can_reset: bool) -> Element<'a, Message> {
    let reset = button(
        container(text(crate::fl!("toolbar-reset")).size(12.5))
            .height(28)
            .align_y(Center),
    )
    .height(28)
    .padding([0, 12])
    .on_press_maybe(can_reset.then_some(Message::ArrangeMarkup(Change::Reset)))
    .style(move |theme, status| {
        let s = Scheme::of(theme);
        if !can_reset {
            return button::Style {
                background: Some(bar::field(theme).into()),
                text_color: s.disabled,
                border: iced::border::rounded(8.0),
                ..Default::default()
            };
        }
        let bg = match status {
            button::Status::Pressed => s.pressed,
            button::Status::Hovered => s.hover,
            _ => bar::field(theme),
        };
        button::Style {
            background: Some(bg.into()),
            text_color: bar::title(theme),
            border: iced::border::rounded(8.0)
                .width(1.0)
                .color(bar::hairline(theme)),
            ..Default::default()
        }
    });
    let done = button(
        container(
            text(crate::fl!("toolbar-done"))
                .size(12.5)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }),
        )
        .height(28)
        .align_y(Center),
    )
    .height(28)
    .padding([0, 18])
    .on_press(Message::ArrangeMarkup(Change::Done))
    .style(|theme, status| button::Style {
        background: Some(bar::cta_fill(theme, status).into()),
        text_color: bar::cta_ink(theme),
        border: iced::border::rounded(8.0),
        ..Default::default()
    });
    container(
        Row::new()
            .align_y(Center)
            .push(reset)
            .push(space::horizontal())
            .push(done),
    )
    .width(Fill)
    .height(FOOTER_H)
    .padding([0.0, PAD_X])
    .align_y(Center)
    .into()
}

struct Input<'a> {
    fit: Fit,
    sheet: SheetLayout,
    state: &'a Arranging,
    count: usize,
}

impl canvas::Program<Message> for Input<'_> {
    type State = bool;

    fn update(
        &self,
        held: &mut bool,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::Event::Mouse;
        let origin = Vector::new(bounds.x, bounds.y);
        let size = bounds.size();
        let pos = cursor.position().map(|pos| pos - origin);
        let change = match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = pos?;
                // Let Reset / Done footer buttons receive clicks directly.
                if self.sheet.in_footer(pos) {
                    return None;
                }
                // Clicking the page scrim outside the sheet closes the sheet.
                if pos.y >= HEIGHT && !self.sheet.sheet_rect.contains(pos) {
                    return Some(
                        canvas::Action::publish(Message::ArrangeMarkup(Change::Done)).and_capture(),
                    );
                }
                if bar_hit(&self.fit, pos).is_none()
                    && self.sheet.hit_card(pos).is_none()
                    && self.sheet.hit_default_well(pos).is_none()
                {
                    return (cursor.is_over(bounds) && pos.y < HEIGHT)
                        .then(canvas::Action::capture);
                }
                *held = true;
                Change::Press { pos, size }
            }
            Mouse(mouse::Event::CursorMoved { position }) if *held && self.state.drag.is_some() => {
                Change::Move {
                    pos: *position - origin,
                    size,
                }
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *held => {
                *held = false;
                Change::Release {
                    pos: pos.unwrap_or(Point::new(-1.0, -1.0)),
                    size,
                }
            }
            _ => return None,
        };
        Some(canvas::Action::publish(Message::ArrangeMarkup(change)).and_capture())
    }

    fn draw(
        &self,
        _: &bool,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Some(drag) = self.state.drag.filter(|drag| drag.started) else {
            return Vec::new();
        };
        let mut frame = Frame::new(renderer, bounds.size());
        let accent = bar::accent(theme);
        let dragging_item = match drag.source {
            DragSource::Item { item, .. } => Some(item),
            DragSource::DefaultSet => None,
        };
        let (target, magnetic_span) = magnetic_target(
            &self.fit,
            &self.sheet,
            bounds.width,
            drag.position,
            self.count,
            dragging_item,
        );
        if let Some(Target::Gap(index)) = target {
            // Live drop-zone ring around the 40 pt markup strip
            let drop_zone = Path::rounded_rectangle(
                Point::new(3.0, 3.0),
                Size::new((bounds.width - 6.0).max(20.0), HEIGHT - 6.0),
                10.0.into(),
            );
            frame.stroke(
                &drop_zone,
                Stroke::default()
                    .with_color(accent.scale_alpha(0.75))
                    .with_width(1.5),
            );
            // Magnetic combine highlight around the parent tool capsule when
            // dragging one of its settings into its magnetic snap zone.
            if let Some((left, right)) = magnetic_span {
                let magnet = Path::rounded_rectangle(
                    Point::new((left - 3.0).max(4.0), 4.0),
                    Size::new((right - left + 6.0).max(24.0), HEIGHT - 8.0),
                    10.0.into(),
                );
                frame.fill(&magnet, accent.scale_alpha(0.14));
                frame.stroke(
                    &magnet,
                    Stroke::default().with_color(accent).with_width(2.0),
                );
            }
            if matches!(drag.source, DragSource::Item { .. }) {
                let x = self
                    .fit
                    .slots
                    .iter()
                    .find(|slot| slot.index == index)
                    .map_or_else(
                        || {
                            self.fit
                                .slots
                                .last()
                                .map_or(START, |slot| slot.x + slot.width + 2.0)
                        },
                        |slot| slot.x - 1.0,
                    );
                frame.stroke(
                    &Path::line(Point::new(x, 6.0), Point::new(x, HEIGHT - 6.0)),
                    Stroke::default()
                        .with_color(accent)
                        .with_width(2.0)
                        .with_line_cap(canvas::LineCap::Round),
                );
                frame.fill(&Path::circle(Point::new(x, 6.0), 2.5), accent);
                frame.fill(&Path::circle(Point::new(x, HEIGHT - 6.0), 2.5), accent);
            }
        }

        let ghost_w = drag.ghost_width.clamp(72.0, 220.0);
        let ghost_h = 30.0;
        let top_left = drag.position - Vector::new(ghost_w / 2.0, ghost_h / 2.0);
        // Subtle drop shadow halo
        let shadow = Path::rounded_rectangle(
            top_left + Vector::new(0.0, 4.0),
            Size::new(ghost_w, ghost_h),
            9.0.into(),
        );
        frame.fill(
            &shadow,
            Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
                0.35
            } else {
                0.14
            }),
        );
        let ghost = Path::rounded_rectangle(top_left, Size::new(ghost_w, ghost_h), 8.0.into());
        frame.fill(&ghost, bar::menu_fill(theme).scale_alpha(0.96));
        frame.stroke(&ghost, Stroke::default().with_color(accent).with_width(1.5));
        let label = match drag.source {
            DragSource::Item { item, .. } => capsules::label(item),
            DragSource::DefaultSet => crate::fl!("toolbar-reset"),
        };
        frame.fill_text(canvas::Text {
            content: label,
            position: drag.position,
            color: bar::title(theme),
            size: iced::Pixels(12.0),
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &bool,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        // Only return a non-None interaction while actively dragging so Iced's
        // `Stack` does not levitate the cursor and block wheel scrolling over
        // the sheet's scrollable cards underneath. Individual cards supply the
        // `Grab` hover cursor via `mouse_area`.
        if self.state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_labels_then_compacts_right_to_left_then_overflows_settings() {
        let layout = MarkupBar {
            items: vec![
                Item::Pen,
                Item::PenColor,
                Item::PenThickness,
                Item::Eraser,
                Item::NoteColor,
                Item::Note,
            ],
        };
        let wide = Fit::new(&layout, 1000.0);
        assert!(wide.named);
        assert!(wide.slots[1].docked && wide.slots[2].docked);
        assert!(!wide.slots[4].docked);
        let narrow = Fit::new(&layout, 500.0);
        assert!(!narrow.named);
        assert!(!narrow.slots[1].compact);
        assert!(narrow.slots[4].compact);
        let tiny = Fit::new(&layout, 230.0);
        assert!(tiny.hidden.contains(&Item::NoteColor));
        assert!(tiny.slots.iter().any(|slot| slot.item == Item::Note));
    }

    #[test]
    fn adding_a_setting_docks_it_but_dragging_can_undock_it() {
        let layout = MarkupBar::default();
        let item = Item::PenColor;
        let docked = dropped(&layout, item, Target::Gap(click_destination(&layout, item)));
        assert_eq!(docked.items[1], item);
        let undocked = dropped(&docked, item, Target::Gap(docked.items.len()));
        assert_eq!(undocked.items.last(), Some(&item));
        assert_eq!(dropped(&undocked, item, Target::Sheet), layout);
    }

    #[test]
    fn sheet_flow_keeps_every_tool_and_setting_inside_bounds_and_hittable() {
        for width in [420.0, 640.0, 950.0, 1400.0] {
            let sheet = SheetLayout::compute(Size::new(width, 900.0), 0.0);
            assert_eq!(sheet.cards.len(), Item::TOOLS.len() + Item::SETTINGS.len());
            for card in &sheet.cards {
                let r = sheet.screen_rect(card.rect);
                assert!(
                    r.x >= sheet.sheet_rect.x + PAD_X - 0.5
                        && r.x + r.width
                            <= sheet.sheet_rect.x + sheet.sheet_rect.width - PAD_X + 0.5,
                    "card {:?} overflowed sheet at width {width}: {r:?} vs {:?}",
                    card.item,
                    sheet.sheet_rect
                );
                if sheet.body_rect.contains(r.center()) {
                    let hit = sheet.hit_card(r.center());
                    assert_eq!(
                        hit.map(|(item, _)| item),
                        Some(card.item),
                        "center hit mismatch for {:?} at width {width}",
                        card.item
                    );
                }
            }
            // No two cards overlap
            for i in 0..sheet.cards.len() {
                for j in (i + 1)..sheet.cards.len() {
                    let a = sheet.cards[i].rect;
                    let b = sheet.cards[j].rect;
                    let overlap_x = a.x < b.x + b.width - 0.5 && b.x < a.x + a.width - 0.5;
                    let overlap_y = a.y < b.y + b.height - 0.5 && b.y < a.y + a.height - 0.5;
                    assert!(
                        !(overlap_x && overlap_y),
                        "cards {:?} and {:?} overlap at width {width}: {a:?} vs {b:?}",
                        sheet.cards[i].item,
                        sheet.cards[j].item
                    );
                }
            }
        }
    }
}
