//! One file dropped on a side follows the same chooser and ownership checks
//! as Side by Side. A side never means "insert these pages".
use super::*;
use iced::{Point, Rectangle};
use settings::SplitOrientation;
use std::time::Instant;

#[cfg(test)]
thread_local! {
    pub(in crate::app) static TEST_EDGE_TIME: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

pub(in crate::app) fn edge_now() -> Instant {
    #[cfg(test)]
    if let Some(now) = TEST_EDGE_TIME.get() {
        return now;
    }
    Instant::now()
}

#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct Hold {
    pub(in crate::app) edge: Edge,
    pub(in crate::app) tab: Option<DocId>,
    pub(in crate::app) generation: u64,
    deadline: Instant,
    visible: bool,
}

impl Hold {
    pub(in crate::app) fn ready(
        self,
        edge: Option<Edge>,
        tab: Option<DocId>,
        now: Instant,
    ) -> bool {
        self.visible && self.tab == tab && Some(self.edge) == edge && now >= self.deadline
    }

    fn wake(self, id: window::Id) -> Task<Message> {
        if self.visible {
            return Task::none();
        }
        Task::perform(
            futures_timer::Delay::new(self.deadline.saturating_duration_since(edge_now())),
            move |_| Message::EdgeWake(id, self.generation),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::app) struct Edge {
    owner: DocId,
    side: Pane,
    orientation: SplitOrientation,
    area: Rectangle,
}

impl Window {
    /// Use the visible document as the command target, including when a
    /// background tab was dragged without first selecting it.
    pub(in crate::app) fn edge_companion(&self, carried: DocId) -> Option<DocId> {
        let active = self.active_tab();
        if self.comparison_state.is_some() || !active.can_choose() {
            return None;
        }
        if active.id != carried {
            return self
                .tabs
                .iter()
                .find(|t| t.id == carried && t.can_share_pane())
                .map(|t| t.id);
        }
        self.neighbor(carried).or_else(|| {
            self.tabs
                .iter()
                .rev()
                .find(|t| t.id != carried && t.can_share_pane())
                .map(|t| t.id)
        })
    }

    pub(in crate::app) fn track_edge(
        &mut self,
        id: window::Id,
        edge: Option<Edge>,
        tab: Option<DocId>,
        delay: settings::EdgeSplitDelay,
    ) -> Task<Message> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let Some((edge, delay)) = edge.zip(delay.duration()) else {
            self.file_split = None;
            return Task::none();
        };
        if self
            .file_split
            .is_some_and(|h| h.edge == edge && h.tab == tab)
        {
            return Task::none();
        }
        let hold = Hold {
            edge,
            tab,
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            deadline: edge_now() + delay,
            visible: delay.is_zero(),
        };
        self.file_split = Some(hold);
        hold.wake(id)
    }

    pub(in crate::app) fn wake_edge(&mut self, id: window::Id, generation: u64) -> Task<Message> {
        let owner = self.active_tab().id;
        if let Some(hold) = self.file_split.as_mut()
            && hold.generation == generation
            && hold.edge.owner == owner
        {
            hold.visible = edge_now() >= hold.deadline;
            return hold.wake(id);
        }
        Task::none()
    }

    pub(in crate::app) fn split_area(&self, image: bool) -> Option<Rectangle> {
        let tab = self.active_tab();
        if self.comparison_state.is_some() || !tab.can_choose() || self.settings_open {
            return None;
        }
        if tab
            .reading_pdf()
            .is_some_and(|pdf| pdf.rename_in_progress() || (image && pdf.markup_bar_shown()))
        {
            return None;
        }
        let area = self.document_area()?;
        (area.width >= 180. && area.height >= 200.).then_some(area)
    }

    pub(in crate::app) fn split_targets(&self, image: bool) -> Option<[Edge; 4]> {
        let area = self.split_area(image)?;
        let owner = self.active_tab().id;
        use SplitOrientation::{Horizontal, Vertical};
        Some(
            [
                (Vertical, Pane::First),
                (Vertical, Pane::Second),
                (Horizontal, Pane::First),
                (Horizontal, Pane::Second),
            ]
            .map(|(orientation, side)| Edge {
                owner,
                orientation,
                side,
                area,
            }),
        )
    }

    pub(in crate::app) fn split_edge(&self, at: Point, image: bool) -> Option<Edge> {
        if self
            .active_tab()
            .reading_pdf()
            .is_some_and(|p| p.drops_on_pages(at.x, at.y))
        {
            return None;
        }
        self.split_targets(image)?
            .into_iter()
            .find(|edge| edge.bounds().contains(at))
    }

    pub(in crate::app) fn file_edge(
        &self,
        event: &DragEvent,
        info: prev::dnd::DragPayloadInfo,
    ) -> Option<Edge> {
        let (x, y) = match event {
            DragEvent::Entered {
                accepted: true,
                x,
                y,
                ..
            } if info.file_count == 1 => (*x, *y),
            DragEvent::Moved { x, y, .. } if self.drag_accepted && info.file_count == 1 => (*x, *y),
            DragEvent::Dropped { x, y, mime, .. }
                if mime == prev::dnd::URI_LIST_MIME && info.file_count <= 1 =>
            {
                (*x, *y)
            }
            _ => return None,
        };
        self.split_edge(Point::new(x as f32, y as f32), info.is_single_image)
    }
}

impl Prev {
    pub(in crate::app) fn split_carried_tab(
        &mut self,
        id: window::Id,
        carried: DocId,
        mut edge: Edge,
    ) -> Task<Message> {
        let window = &self.windows[&id];
        let Some(other) = window.edge_companion(carried) else {
            return Task::none();
        };
        if other != carried {
            edge.side = edge.side.other();
        }
        self.open_on_side(id, edge, Choice::Tab(other))
    }

    pub(in crate::app) fn open_on_side(
        &mut self,
        id: window::Id,
        edge: Edge,
        item: Choice,
    ) -> Task<Message> {
        if self.active(id) != Some(edge.owner)
            || self.windows[&id].comparison_state.is_some()
            || self.window_busy(id)
            || self.quit_in_progress()
        {
            return Task::none();
        }
        let Some(open) = self.show_split(edge.owner, Some(edge.orientation)) else {
            return Task::none();
        };
        let Some(ticket) = self.windows[&id].choosing().map(|c| c.ticket) else {
            return open;
        };
        let swap = if edge.side == Pane::First {
            self.choose(ticket, Choice::Swap)
        } else {
            Task::none()
        };
        Task::batch([open, swap, self.choose(ticket, item)])
    }

    // The half-page preview is reserved for an armed drop. The four
    // smaller targets remain visible throughout the drag, including dwell.
    pub(in crate::app) fn side_preview(&self, id: window::Id) -> Option<Element<'static, Message>> {
        let win = &self.windows[&id];
        let edge = if let Some(hold) = win.file_split {
            hold.visible.then_some(hold.edge)?
        } else {
            let drag = self.window_drop.as_ref()?;
            let window_drop::Over::Edge(target, edge) = drag.over? else {
                return None;
            };
            (id == target && !drag.cancelled && drag.chosen).then_some(edge)?
        };
        (win.active_tab().id == edge.owner && !win.settings_open && win.comparison_state.is_none())
            .then(|| edge_preview(edge))
    }

    pub(in crate::app) fn split_rails(&self, id: window::Id) -> Option<Element<'static, Message>> {
        let delay = self.settings.edge_split_delay.duration()?;
        let win = &self.windows[&id];
        let mut hovered = None;
        let mut ready = false;
        let mut deadline = None;
        if let Some(hold) = win.file_split {
            hovered = Some(hold.edge);
            ready = hold.visible;
            deadline = Some(hold.deadline);
        } else if let Some(drag) = self
            .window_drop
            .as_ref()
            .filter(|d| !d.cancelled && d.docs.len() == 1)
        {
            let own = self.new_window_card == Some(id) && win.edge_companion(drag.doc).is_some();
            if !own
                && (drag.armed != Some(id) || !self.tab(drag.doc).is_some_and(Tab::can_share_pane))
            {
                return None;
            }
            if let Some((window_drop::Spot::Edge(target, edge), since)) = drag.spot
                && target == id
            {
                hovered = Some(edge);
                ready = drag.chosen;
                deadline = Some(since + delay);
            }
        } else if !(win.drag_rails
            || self.new_window_card == Some(id)
                && win
                    .strip
                    .dragging()
                    .and_then(|d| win.edge_companion(d.doc))
                    .is_some())
        {
            return None;
        }
        let targets = win.split_targets(false)?;
        let mut layers = iced::widget::Stack::new().width(Fill).height(Fill);
        if let Some(half) = self.side_preview(id) {
            layers = layers.push(half);
        }
        for edge in targets {
            let selected = Some(edge) == hovered;
            let until = if selected && !ready { deadline } else { None };
            layers = layers.push(edge.view(selected && ready, until, delay));
        }
        Some(layers.into())
    }
}

impl Edge {
    pub(in crate::app) fn bounds(self) -> Rectangle {
        let area = self.area;
        let (space_x, space_y) = card_margins(area);
        let pad = 8_f32.min(space_x / 5.).min(space_y / 5.);
        let first = self.side == Pane::First;
        if self.orientation == SplitOrientation::Vertical {
            let width = (space_x - 2. * pad).min(104.);
            let height = (area.height * 0.5).clamp(80., 264.);
            Rectangle {
                x: area.x + if first { pad } else { area.width - pad - width },
                y: area.center_y() - height / 2.,
                width,
                height,
            }
        } else {
            let width = (area.width * 0.42).clamp(100., 296.);
            let height = (space_y - 2. * pad).min(58.).min(area.height * 0.20);
            Rectangle {
                x: area.center_x() - width / 2.,
                y: area.y
                    + if first {
                        pad
                    } else {
                        area.height - pad - height
                    },
                width,
                height,
            }
        }
    }

    fn view(
        self,
        ready: bool,
        until: Option<Instant>,
        delay: std::time::Duration,
    ) -> Element<'static, Message> {
        use iced::widget::{column, row, text};
        use ui::reading as bar;
        let rect = self.bounds();
        let (symbol, name) = match (self.orientation, self.side) {
            (SplitOrientation::Vertical, Pane::First) => {
                ("rectangle.lefthalf.filled", "Split Left")
            }
            (SplitOrientation::Vertical, Pane::Second) => {
                ("rectangle.righthalf.filled", "Split Right")
            }
            (SplitOrientation::Horizontal, Pane::First) => {
                ("rectangle.tophalf.filled", "Split Top")
            }
            (SplitOrientation::Horizontal, Pane::Second) => {
                ("rectangle.bottomhalf.filled", "Split Bottom")
            }
        };
        let tint = if ready {
            bar::SymbolTint::Active
        } else {
            bar::SymbolTint::Ink
        };
        let icon = bar::sf_symbol(symbol, Icon::TwoPager, 16., 18, true, tint);
        let label = if ready {
            "Release to split"
        } else if until.is_some() {
            "Hold to split"
        } else {
            name
        };
        let content: Element<'static, Message> = if rect.width >= 142. && rect.height >= 22. {
            let caption = text(label)
                .size(12)
                .font(bar::name_font())
                .wrapping(text::Wrapping::None);
            row![icon, caption].spacing(7).align_y(Center).into()
        } else if rect.width >= 98. && rect.height >= 52. {
            let caption = text(label)
                .size(12)
                .font(bar::name_font())
                .wrapping(text::Wrapping::Word)
                .width(Fill)
                .align_x(Center);
            container(column![icon, caption].spacing(6).width(Fill).align_x(Center))
                .width(Fill)
                .padding([0, 8])
                .into()
        } else {
            icon
        };
        let card = container(content)
            .center_x(rect.width)
            .center_y(rect.height)
            .style(move |theme| {
                let progress = if ready {
                    1.
                } else if let Some(end) = until {
                    let left = end.saturating_duration_since(edge_now()).as_secs_f32();
                    0.25 + 0.55 * (1. - left / delay.as_secs_f32()).clamp(0., 1.)
                } else {
                    0.
                };
                let accent = bar::accent(theme);
                let blend = |base: Color, t: f32| {
                    Color::from_rgba(
                        base.r + (accent.r - base.r) * t,
                        base.g + (accent.g - base.g) * t,
                        base.b + (accent.b - base.b) * t,
                        0.94,
                    )
                };
                container::Style::default()
                    .color(if ready {
                        bar::active_ink(theme)
                    } else {
                        bar::title(theme)
                    })
                    .background(blend(bar::menu_fill(theme), progress * 0.14))
                    .border(
                        iced::border::rounded(12)
                            .width(1. + 1.5 * progress)
                            .color(blend(bar::hairline(theme), progress)),
                    )
            });
        let layer = container(card)
            .padding(iced::Padding::default().top(rect.y).left(rect.x))
            .width(Fill)
            .height(Fill);
        if let Some(end) = until {
            pdf_window::redraws(layer, end)
        } else {
            layer.into()
        }
    }
}

fn edge_preview(edge: Edge) -> Element<'static, Message> {
    let mut slot = edge.area;
    let gap = ui::resize::HANDLE_WIDTH;
    match edge.orientation {
        SplitOrientation::Vertical => {
            slot.width = (slot.width - gap) / 2.;
            if edge.side == Pane::Second {
                slot.x += slot.width + gap;
            }
        }
        SplitOrientation::Horizontal => {
            slot.height = (slot.height - gap) / 2.;
            if edge.side == Pane::Second {
                slot.y += slot.height + gap;
            }
        }
    }
    Element::new(HalfPreview {
        slot: slot.shrink(8.),
        canvas: edge.area,
    })
}

/// Keep the outline and tint off the middle controls, even when the
/// horizontal divider would pass directly through the card titles.
struct HalfPreview {
    slot: Rectangle,
    canvas: Rectangle,
}

impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for HalfPreview {
    fn size(&self) -> iced::Size<iced::Length> {
        iced::Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _: &iced::advanced::renderer::Style,
        _: iced::advanced::Layout<'_>,
        _: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::{Renderer as _, renderer::Quad};
        let area = self.canvas;
        let (x, y) = card_margins(area);
        let accent = ui::reading::accent(theme);
        for clip in [
            Rectangle { height: y, ..area },
            Rectangle {
                y: area.y + area.height - y,
                height: y,
                ..area
            },
            Rectangle {
                y: area.y + y,
                width: x,
                height: area.height - 2. * y,
                ..area
            },
            Rectangle {
                x: area.x + area.width - x,
                y: area.y + y,
                width: x,
                height: area.height - 2. * y,
            },
        ] {
            if let Some(bounds) = clip.intersection(viewport)
                && bounds.intersection(&self.slot).is_some()
            {
                renderer.with_layer(bounds, |r| {
                    r.fill_quad(
                        Quad {
                            bounds: self.slot,
                            border: iced::border::rounded(12).width(2.).color(accent),
                            ..Default::default()
                        },
                        accent.scale_alpha(0.10),
                    );
                });
            }
        }
    }
}

// The card group, including its footer, is centred in both layouts.
fn card_margins(area: Rectangle) -> (f32, f32) {
    let (add, _) = pdf_window::drop_card_bounds(area);
    let single = pdf_window::join_card_bounds(area.size());
    (
        (add.x - area.x).min(single.x),
        (add.y - area.y).min(single.y),
    )
}
