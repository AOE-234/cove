//! The markup strip has a single ordered row. Layout coordinates serve both
//! the visible buttons and arranging, so pointer drops agree with the strip.
use iced::keyboard::{Key, key::Named};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, Row, button, container, responsive, space, stack, text};
use iced::{Point, Rectangle, Renderer, Size, Vector, mouse};
use prev_store::settings::{MarkupBar, MarkupItem as Item};

use super::{capsules, options, *};
use crate::pdf::window::reading_bar::arranging::tray_tile;

pub(super) const HEIGHT: f32 = 40.0;
const START: f32 = 8.0;
const MORE_WIDTH: f32 = 35.0;
const SIDE: f32 = 20.0;
const HEADER: f32 = 40.0;
const TILE_WIDTH: f32 = 76.0;
const TILE_HEIGHT: f32 = 62.0;
const GAP: f32 = 6.0;
const BOTTOM: f32 = 12.0;
const LABEL_HEIGHT: f32 = 19.0;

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
        // Measure each label once. The contextual dots always have the
        // same slot, even for tools that have no quick colors.
        let labeled: Vec<_> = layout
            .items
            .iter()
            .map(|&item| match item {
                Item::QuickColors => 67.0,
                _ if item.parent().is_some() => capsules::width(item, false),
                _ => (34.0 + ui::font::measure(&capsules::label(item), Type::LabelSmall)).ceil(),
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
                slot.width = if slot.compact {
                    65.0
                } else if named || parent.is_some() || slot.item == Item::QuickColors {
                    labeled[slot.index]
                } else {
                    29.0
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
            while !fits && !slots.is_empty() {
                let index = slots
                    .iter()
                    .rposition(|slot| slot.item.parent().is_some())
                    .or_else(|| slots.iter().position(|slot| slot.item == Item::QuickColors))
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
    Press { pos: Point, width: f32 },
    Move { pos: Point, width: f32 },
    Release { pos: Point, width: f32 },
    Cancel,
}

#[derive(Debug, Default)]
pub struct Arranging {
    drag: Option<Drag>,
    selected: Option<Item>,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    item: Item,
    start: Point,
    position: Point,
    started: bool,
}

#[derive(Clone, Copy)]
enum Target {
    Gap(usize),
    Tray,
}

struct Tray {
    groups: [Vec<Item>; 2],
    columns: usize,
}

impl Tray {
    fn new(layout: &MarkupBar, width: f32) -> Self {
        let tools = Item::TOOLS.into_iter().chain([Item::QuickColors]);
        let groups = [
            tools.filter(|item| !layout.items.contains(item)).collect(),
            Item::SETTINGS
                .into_iter()
                .filter(|item| !layout.items.contains(item))
                .collect(),
        ];
        let columns = (((width - 2.0 * SIDE + GAP) / (TILE_WIDTH + GAP)).floor() as usize).max(1);
        Self { groups, columns }
    }

    fn height(&self) -> f32 {
        1.0 + HEADER + LABEL_HEIGHT * 2.0 + BOTTOM + self.rows_height(0) + self.rows_height(1)
    }

    fn rows_height(&self, group: usize) -> f32 {
        let rows = self.groups[group].len().div_ceil(self.columns);
        if rows == 0 {
            0.0
        } else {
            rows as f32 * (TILE_HEIGHT + GAP) - GAP
        }
    }

    fn hit(&self, pos: Point) -> Option<Item> {
        for (group, items) in self.groups.iter().enumerate() {
            let top = HEIGHT
                + 1.0
                + HEADER
                + LABEL_HEIGHT
                + if group == 0 {
                    0.0
                } else {
                    LABEL_HEIGHT + self.rows_height(0)
                };
            for (index, item) in items.iter().enumerate() {
                let rect = Rectangle::new(
                    Point::new(
                        SIDE + (index % self.columns) as f32 * (TILE_WIDTH + GAP),
                        top + (index / self.columns) as f32 * (TILE_HEIGHT + GAP),
                    ),
                    Size::new(TILE_WIDTH, TILE_HEIGHT),
                );
                if rect.contains(pos) {
                    return Some(*item);
                }
            }
        }
        None
    }
}

fn bar_hit(fit: &Fit, pos: Point) -> Option<Item> {
    if !(0.0..HEIGHT).contains(&pos.y) {
        return None;
    }
    fit.slots
        .iter()
        .find(|slot| (slot.x..slot.x + slot.width).contains(&pos.x))
        .map(|slot| slot.item)
}

fn target(fit: &Fit, tray: &Tray, width: f32, pos: Point, count: usize) -> Option<Target> {
    if !(0.0..width).contains(&pos.x) || !(0.0..HEIGHT + tray.height()).contains(&pos.y) {
        return None;
    }
    if pos.y >= HEIGHT {
        return Some(Target::Tray);
    }
    Some(Target::Gap(
        fit.slots
            .iter()
            .find(|slot| pos.x < slot.x + slot.width / 2.0)
            .map_or(count, |slot| slot.index),
    ))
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
            Change::Cancel => {
                if !state.drag.take().is_some_and(|drag| drag.started) {
                    self.markup_customizing = None;
                }
            }
            Change::Press { pos, width } => {
                let fit = Fit::new(layout, width);
                let tray = Tray::new(layout, width);
                state.drag = bar_hit(&fit, pos)
                    .or_else(|| tray.hit(pos))
                    .map(|item| Drag {
                        item,
                        start: pos,
                        position: pos,
                        started: false,
                    });
            }
            Change::Move { pos, .. } => {
                if let Some(drag) = &mut state.drag {
                    drag.position = pos;
                    drag.started |= drag.start.distance(pos) > 4.0;
                }
            }
            Change::Release { pos, width } => {
                if let Some(drag) = state.drag.take() {
                    let fit = Fit::new(layout, width);
                    let tray = Tray::new(layout, width);
                    if drag.started || pos.distance(drag.start) > 4.0 {
                        if let Some(to) = target(&fit, &tray, width, pos, layout.items.len()) {
                            state.selected = (!matches!(to, Target::Tray)).then_some(drag.item);
                            changed = Some(dropped(layout, drag.item, to));
                        }
                    } else {
                        state.selected = Some(drag.item);
                        if !layout.items.contains(&drag.item) {
                            changed = Some(dropped(
                                layout,
                                drag.item,
                                Target::Gap(click_destination(layout, drag.item)),
                            ));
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
                Target::Tray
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
            let tray = Tray::new(&self.markup_layout, size.width);
            let mut strip = Row::new().align_y(Center);
            for (index, &slot) in fit.slots.iter().enumerate() {
                if index > 0 {
                    strip = strip.push(space().width(if slot.docked { 1.0 } else { 2.0 }));
                }
                let preview = capsules::preview(slot.item, viewer);
                let block = container(preview)
                    .center_x(slot.width)
                    .center_y(28.0)
                    .style(|theme| {
                        container::Style::default()
                            .background(bar::field(theme))
                            .border(iced::border::rounded(8.0))
                    });
                strip = strip.push(container(block).style(move |theme| {
                    capsules::outline(theme, 8.0, state.selected == Some(slot.item))
                }));
            }
            let top = container(strip)
                .width(Fill)
                .height(HEIGHT)
                .padding([0, 8])
                .align_y(Center)
                .style(bar::paper);
            let mut groups = Column::new()
                .push(super::super::tips::rule())
                .push(tray_header(
                    self.markup_layout != MarkupBar::default(),
                    state.drag.filter(|drag| drag.started).is_some_and(|drag| {
                        matches!(
                            target(
                                &fit,
                                &tray,
                                size.width,
                                drag.position,
                                self.markup_layout.items.len()
                            ),
                            Some(Target::Tray)
                        )
                    }),
                    !fit.hidden.is_empty(),
                    size.width,
                ));
            for (label, items) in [
                (crate::fl!("markup-more-tools"), &tray.groups[0]),
                (crate::fl!("markup-setting-tiles"), &tray.groups[1]),
            ] {
                let mut group = Column::new().push(
                    container(options::heading(label, 10.5))
                        .height(LABEL_HEIGHT)
                        .align_y(Center),
                );
                let mut tiles = Column::new().spacing(GAP);
                for items in items.chunks(tray.columns) {
                    let row = Row::with_children(items.iter().map(|&item| {
                        let face = container(iced::widget::column![
                            container(capsules::preview(item, viewer))
                                .center_x(Fill)
                                .center_y(38.0),
                            container(text(capsules::label(item)).size(10.5))
                                .center_x(Fill)
                                .center_y(20.0),
                        ])
                        .width(TILE_WIDTH)
                        .height(TILE_HEIGHT)
                        .style(|theme| container::Style::default().color(bar::ink(theme)));
                        tray_tile(face.into(), state.drag.is_some_and(|drag| drag.started))
                    }))
                    .spacing(GAP);
                    tiles = tiles.push(row);
                }
                group = group.push(tiles);
                groups = groups.push(container(group).padding([0.0, SIDE]));
            }
            let tray_view = container(groups)
                .width(Fill)
                .height(tray.height())
                .padding(iced::Padding::default().bottom(BOTTOM))
                .style(bar::paper);
            let height = HEIGHT + tray.height();
            let input = iced::widget::canvas(Input {
                fit,
                tray,
                state,
                count: self.markup_layout.items.len(),
            })
            .width(Fill)
            .height(height);
            stack![iced::widget::column![top, tray_view], input]
                .width(Fill)
                .height(height)
                .into()
        })
        .height(Length::Shrink)
        .into()
    }
}

fn tray_header<'a>(
    reset: bool,
    dropping: bool,
    overflow: bool,
    width: f32,
) -> Element<'a, Message> {
    let title = text(crate::fl!("markup-customize-title"))
        .size(13)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::title(theme)),
        });
    let hint = if dropping {
        crate::fl!("toolbar-customize-drop-hint")
    } else if overflow && width < 950.0 {
        crate::fl!("markup-customize-overflow")
    } else {
        crate::fl!("markup-customize-hint")
    };
    let reset = button(text(crate::fl!("toolbar-reset")).size(11))
        .height(24)
        .padding([0, 8])
        .on_press_maybe(reset.then_some(Message::ArrangeMarkup(Change::Reset)))
        .style(|theme, status| bar::choice_style(theme, status, false));
    let done = button(text(crate::fl!("toolbar-done")).size(11))
        .height(24)
        .padding([0, 10])
        .on_press(Message::ArrangeMarkup(Change::Done))
        .style(|theme, status| button::Style {
            background: Some(palette::note_button(Rgb::CREAM_CORAL, theme, status).into()),
            text_color: bar::tone(theme, 0xfffdfa, 0x24201d),
            border: iced::border::rounded(7.0),
            ..Default::default()
        });
    let mut row = Row::new().spacing(8).align_y(Center).push(title);
    if width >= 640.0 {
        row = row.push(text(hint).size(11).style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        }));
    }
    container(row.push(space::horizontal()).push(reset).push(done))
        .width(Fill)
        .height(HEADER)
        .padding([0.0, SIDE])
        .align_y(Center)
        .into()
}

struct Input<'a> {
    fit: Fit,
    tray: Tray,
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
        let width = bounds.width;
        let pos = cursor.position().map(|pos| pos - origin);
        let change = match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = pos?;
                if bar_hit(&self.fit, pos).is_none() && self.tray.hit(pos).is_none() {
                    return (cursor.is_over(bounds) && pos.y < HEIGHT)
                        .then(canvas::Action::capture);
                }
                *held = true;
                Change::Press { pos, width }
            }
            Mouse(mouse::Event::CursorMoved { position }) if *held && self.state.drag.is_some() => {
                Change::Move {
                    pos: *position - origin,
                    width,
                }
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *held => {
                *held = false;
                Change::Release {
                    pos: pos.unwrap_or(Point::new(-1.0, -1.0)),
                    width,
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
        if let Some(Target::Gap(index)) = target(
            &self.fit,
            &self.tray,
            bounds.width,
            drag.position,
            self.count,
        ) {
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
                            .map_or(8.0, |slot| slot.x + slot.width + 2.0)
                    },
                    |slot| slot.x - 1.0,
                );
            frame.stroke(
                &Path::line(Point::new(x, 4.0), Point::new(x, HEIGHT - 4.0)),
                Stroke::default()
                    .with_color(bar::accent(theme))
                    .with_width(2.0),
            );
        }
        let top_left = drag.position - Vector::new(38.0, 12.0);
        let ghost = Path::rounded_rectangle(top_left, Size::new(76.0, 24.0), 7.0.into());
        frame.fill(&ghost, bar::tone(theme, 0xfffdfa, 0x302a26));
        frame.stroke(&ghost, Stroke::default().with_color(bar::accent(theme)));
        frame.fill_text(canvas::Text {
            content: capsules::label(drag.item),
            position: drag.position,
            color: bar::ink(theme),
            size: iced::Pixels(10.5),
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &bool,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor
            .position_in(bounds)
            .is_some_and(|pos| bar_hit(&self.fit, pos).is_some() || self.tray.hit(pos).is_some())
        {
            mouse::Interaction::Grab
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
                Item::QuickColors,
            ],
        };
        let wide = Fit::new(&layout, 1000.0);
        assert!(wide.named);
        assert!(wide.slots[1].docked && wide.slots[2].docked);
        assert!(!wide.slots[4].docked);
        let narrow = Fit::new(&layout, 490.0);
        assert!(!narrow.named);
        assert!(!narrow.slots[1].compact);
        assert!(narrow.slots[4].compact);
        let tiny = Fit::new(&layout, 230.0);
        assert!(tiny.hidden.contains(&Item::NoteColor));
        assert!(tiny.slots.iter().any(|slot| slot.item == Item::QuickColors));
    }

    #[test]
    fn adding_a_setting_docks_it_but_dragging_can_undock_it() {
        let layout = MarkupBar::default();
        let item = Item::PenColor;
        let docked = dropped(&layout, item, Target::Gap(click_destination(&layout, item)));
        assert_eq!(docked.items[1], item);
        let undocked = dropped(&docked, item, Target::Gap(docked.items.len()));
        assert_eq!(undocked.items.last(), Some(&item));
        assert_eq!(dropped(&undocked, item, Target::Tray), layout);
    }
}
