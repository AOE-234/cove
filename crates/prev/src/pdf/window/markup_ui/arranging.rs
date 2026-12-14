//! The existing marking strip and a shared, scrollable catalog for both rows.
//! The visible cards and their hit rectangles come from the same layout.
use super::super::reading_bar::customize::{
    Customize, Geometry, Item as Action, Target, TargetBar,
};
use super::favorites::{self, FavoriteEvent};
use iced::widget::{Column, Row, button, container, responsive, scrollable, space, stack, text};
use iced::{Alignment, Point, Rectangle, Shadow, Size, Vector, mouse};
use prev_store::settings::Favorite;
use prev_store::settings::{MarkupBar, MarkupItem as Item};

use super::marking_row::Mark;
use super::{capsules, *};

pub(in crate::pdf::window) const HEIGHT: f32 = 40.0;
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
        let (favorite_rows, _, favorite_h) = flow_items(
            &fav_specs,
            inner_width,
            0.,
            first_y,
            FAVORITE_H,
            CARD_GAP,
            CARD_GAP,
        );
        let tools_cards_y = first_y
            + if favorites.is_empty() {
                0.
            } else {
                favorite_h + 14. + SECTION_HEADING_H + SECTION_GAP
            };
        let (tool_rows, _, tools_h) = flow_items(
            &tool_specs,
            inner_width,
            0.0,
            tools_cards_y,
            TOOL_CARD_H,
            CARD_GAP,
            CARD_GAP,
        );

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
        let (reading_rows, _, reading_h) = flow_items(
            &reading_specs,
            inner_width,
            0.,
            reading_y,
            READING_H,
            CARD_GAP,
            CARD_GAP,
        );
        cards.extend(reading_rows.iter().flatten().copied());
        let settings_top = reading_y + reading_h + 14.;
        let groups_y_start = settings_top + SECTION_HEADING_H + SECTION_GAP;

        // First measure each tool's setting group so groups flow and wrap as whole units.
        type MeasuredGroup = (Item, Vec<(Item, f32)>, f32, f32);
        let mut measured_groups: Vec<MeasuredGroup> = Vec::new();
        for &(tool, settings) in &SETTING_GROUPS {
            let specs: Vec<(Item, f32)> = settings
                .iter()
                .map(|&item| {
                    (
                        item,
                        (capsules::width(item, false, false) + 20.0).max(106.0),
                    )
                })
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

impl PdfWindow {
    pub(in crate::pdf::window) fn visible_on_strip(&self, item: Item, width: f32) -> bool {
        self.markup_bar
            && self.markup_layout.items.contains(&item)
            && Fit::new(&self.markup_layout, width)
                .slots
                .iter()
                .any(|slot| slot.item == item)
    }

    pub(in crate::pdf::window) fn arranging_markup<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let state = self.customizing.as_ref().unwrap();
        responsive(move |size| {
            let fit = Fit::new(&self.markup_layout, size.width);
            let drag = state.active_drag();
            let dragging_item = drag.and_then(|d| d.item).map(Action::on_strip);
            let over_strip = drag.is_some_and(|d| matches!(d.target, Target::Strip { .. }));
            let removing_item = drag
                .filter(|d| d.target == Target::Tray)
                .and_then(|d| d.item)
                .map(|item| self.tool_name(item));
            let selected = state
                .selected
                .filter(|_| state.strip_selected)
                .map(Action::on_strip);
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
                    let parent_sel = selected == Some(slot.item);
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
                        let dsel = selected == Some(docked_slot.item);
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
                    let selected = selected == Some(slot.item);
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
                .padding(iced::Padding::default().left(centred_start(size.width, fit.span())))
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

            if let Some(draft) = &self.markup_customizing {
                let rect = editor_rect(size);
                return attached_sheet(top.into(), draft.view(rect.size()), rect.size(), false);
            }
            let sheet =
                SheetLayout::compute(size, state.scroll_y, state.target, &self.toolbar_favorites);
            // 2. Attached floating sheet body
            let mut body = Column::new().width(sheet.inner_width);
            body = body.push(space().height(SECTION_TOP));
            let on_either = |item| {
                self.markup_layout.items.contains(&item)
                    || self.main_has(state.target, Action::from_strip(item))
            };
            if !sheet.favorite_rows.is_empty() {
                body = body
                    .push(section_heading(crate::fl!("toolbar-favorites")))
                    .push(space().height(SECTION_GAP));
                let mut rows = Column::new().spacing(CARD_GAP);
                for cards in &sheet.favorite_rows {
                    let mut row = Row::new().spacing(CARD_GAP);
                    for card in cards {
                        let Item::Favorite(id) = card.item else {
                            continue;
                        };
                        let width = card.rect.width - EDIT_W;
                        let icon = self.favorite_face(id, true, width - 16.);
                        let face = card_container(
                            icon,
                            width,
                            FAVORITE_H,
                            on_either(card.item),
                            dragging_item == Some(card.item),
                        );
                        let edit = favorites::small_button(
                            crate::fl!("toolbar-edit-favorite"),
                            FavoriteEvent::Edit(id),
                        );
                        row = row.push(face).push(
                            container(edit)
                                .center_x(EDIT_W - CARD_GAP)
                                .center_y(FAVORITE_H),
                        );
                    }
                    rows = rows.push(row);
                }
                body = body.push(rows).push(space().height(14.));
            }
            body = body.push(section_heading(crate::fl!("markup-section-tools")));
            body = body.push(space().height(SECTION_GAP));

            let mut tools_col = Column::new().spacing(CARD_GAP);
            for row_cards in &sheet.tool_rows {
                let mut row = Row::new().spacing(CARD_GAP).align_y(Center);
                for card in row_cards {
                    let on_bar = on_either(card.item);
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
            body = body
                .push(tools_col)
                .push(space().height(14.))
                .push(section_heading(crate::fl!("toolbar-reading-tools")))
                .push(space().height(SECTION_GAP));
            let mut reading = Column::new().spacing(CARD_GAP);
            for cards in &sheet.reading_rows {
                let mut row = Row::new().spacing(CARD_GAP);
                for card in cards {
                    let item = Action::from_strip(card.item);
                    let icon =
                        container(item.glyph().image_at_opacity(bar::BarScale::Standard, 1.))
                            .height(21.)
                            .align_y(Center)
                            .style(|theme| container::Style::default().color(bar::ink(theme)));
                    let face = Column::new()
                        .align_x(Center)
                        .spacing(2.)
                        .push(icon)
                        .push(text(item.label()).size(11.).wrapping(text::Wrapping::None));
                    row = row.push(card_container(
                        face.into(),
                        card.rect.width,
                        READING_H,
                        on_either(card.item),
                        dragging_item == Some(card.item),
                    ));
                }
                reading = reading.push(row);
            }
            body = body.push(reading);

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
                            let on_bar = on_either(card.item);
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
            let body_view: Element<'_, Message> =
                if sheet.body_content_height > sheet.body_rect.height + 1.0 {
                    super::super::reading_scroll::decorate(
                        scrollable(body_padded)
                            .id("toolbar-catalog")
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
                                Message::Customize(Customize::Scroll(vp.absolute_offset().y))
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

            let highlight_remove = removing_item.is_some();
            let header = sheet_header(self, state, removing_item, sheet.sheet_rect.width);
            let footer = sheet_footer(
                !self.main_standard(state.target) || self.markup_layout != MarkupBar::default(),
            );
            let contents = Column::new()
                .push(header)
                .push(super::super::tips::rule())
                .push(body_view)
                .push(super::super::tips::rule())
                .push(footer);
            attached_sheet(
                top.into(),
                contents.into(),
                sheet.sheet_rect.size(),
                highlight_remove,
            )
        })
        .width(Fill)
        .height(Fill)
        .into()
    }
}

pub(in crate::pdf::window) fn editor_rect(size: Size) -> Rectangle {
    let width = (size.width - 2. * SHEET_MARGIN_X).clamp(260., 564.);
    let height = (size.height - HEIGHT - 8.).clamp(140., 460.);
    Rectangle::new(
        Point::new((size.width - width) / 2., HEIGHT),
        Size::new(width, height),
    )
}

fn attached_sheet<'a>(
    top: Element<'a, Message>,
    contents: Element<'a, Message>,
    size: Size,
    highlight_remove: bool,
) -> Element<'a, Message> {
    let sheet_card = container(contents)
        .width(size.width)
        .height(size.height)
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

    iced::widget::column![top, scrim_and_sheet]
        .width(Fill)
        .height(Fill)
        .into()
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
    bar::hover(
        button(
            container(row)
                .width(inner_width)
                .height(DEFAULT_WELL_H)
                .padding([0, 8])
                .align_y(Center)
                .clip(true),
        )
        .padding(0)
        .style(|theme, status| bar::choice_style(theme, status, false))
        .on_press(Message::Customize(Customize::ResetStrip)),
        crate::fl!("toolbar-reset-strip"),
    )
}

fn sheet_header<'a>(
    window: &PdfWindow,
    state: &super::super::Customizing,
    removing: Option<String>,
    width: f32,
) -> Element<'a, Message> {
    let full = state.target == TargetBar::FullScreen;
    let title = if full {
        crate::fl!("toolbar-customize-title-full-screen")
    } else {
        crate::fl!("toolbar-customize-title")
    };
    let heading = text(title)
        .size(15)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::title(theme)),
        });
    let mut top = Row::new().align_y(Center).push(heading);
    if full && width > 700. {
        top = top
            .push(space().width(16.))
            .push(text(crate::fl!("toolbar-customize-full-screen-hint")).size(11.5))
            .push(space().width(5.))
            .push(text(crate::fl!("toolbar-shared-markup")).size(11.5));
    }
    let accent = removing.is_some();
    let tip = if let Some(item) = removing {
        crate::fl!("markup-customize-drop-remove", item = item)
    } else if let Some(item) = state.tray_selected {
        crate::fl!("toolbar-tray-keys", tool = window.tool_name(item))
    } else if let Some(item) = state.selected {
        let row = if state.strip_selected {
            crate::fl!("toolbar-markup-row")
        } else {
            crate::fl!("toolbar-main-row")
        };
        crate::fl!("toolbar-row-keys", row = row, tool = window.tool_name(item))
    } else if width > 650. {
        crate::fl!("toolbar-unified-hint")
    } else {
        crate::fl!("toolbar-unified-hint-short")
    };
    let subtitle = text(super::super::reading_bar::fit_text(
        &tip,
        12.,
        width - 2. * PAD_X,
    ))
    .size(12)
    .wrapping(text::Wrapping::None)
    .style(move |theme| text::Style {
        color: Some(if accent {
            bar::accent(theme)
        } else {
            bar::paper_hint(theme)
        }),
    });
    container(Column::new().spacing(3).push(top).push(subtitle))
        .width(Fill)
        .height(HEADER_H)
        .padding([0., PAD_X])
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
    .on_press_maybe(can_reset.then_some(Message::Customize(Customize::Reset)))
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
    .on_press(Message::Customize(Customize::Done))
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
            .push(space().width(8.))
            .push(bar::hover(
                favorites::small_button(crate::fl!("toolbar-new-favorite"), FavoriteEvent::New),
                crate::fl!("toolbar-favorite-keys"),
            ))
            .push(space::horizontal())
            .push(done),
    )
    .width(Fill)
    .height(FOOTER_H)
    .padding([0.0, PAD_X])
    .align_y(Center)
    .into()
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
        let docked = dropped(&layout, item, Some(click_destination(&layout, item)));
        assert_eq!(docked.items[1], item);
        let undocked = dropped(&docked, item, Some(docked.items.len()));
        assert_eq!(undocked.items.last(), Some(&item));
        assert_eq!(dropped(&undocked, item, None), layout);
    }

    #[test]
    fn sheet_flow_keeps_every_tool_and_setting_inside_bounds_and_hittable() {
        for width in [420.0, 640.0, 950.0, 1400.0] {
            let sheet = SheetLayout::compute(Size::new(width, 900.0), 0.0, TargetBar::Window, &[]);
            assert_eq!(
                sheet.cards.len(),
                Item::TOOLS.len() + Item::SETTINGS.len() + Action::ALL.len()
            );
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
