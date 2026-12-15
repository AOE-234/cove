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
    /// Whether its spot has come up, filling its half (wish 275).
    pub(in crate::app) fn shown(self) -> bool {
        self.visible && edge_now() >= self.deadline
    }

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
            .find(|edge| edge.takes(at))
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

    /// The edge whose spot fills its half of window `id`, so that letting go
    /// now opens the file there.
    pub(in crate::app) fn chosen_edge(&self, id: window::Id) -> Option<Edge> {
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
            .then_some(edge)
    }

    /// The four spots at the edges of window `id`'s document, there from the
    /// start of a drag they can take to its end. The one chosen grows to fill
    /// its half and the others step aside.
    pub(in crate::app) fn split_rails(&self, id: window::Id) -> Option<Element<'static, Message>> {
        use ui::edge_spots::{Held, edge_spots};
        let delay = self.settings.edge_split_delay.duration()?;
        let win = &self.windows[&id];
        let mut hovered = None;
        if let Some(hold) = win.file_split {
            hovered = Some(hold.edge);
        } else if let Some(drag) = self
            .window_drop
            .as_ref()
            // Wish 276: a window with several tabs splits too, its shown
            // document taking the side.
            .filter(|d| !d.cancelled)
        {
            let own = self.new_window_card == Some(id) && win.edge_companion(drag.doc).is_some();
            if !own
                && (drag.armed != Some(id) || !self.tab(drag.doc).is_some_and(Tab::can_share_pane))
            {
                return None;
            }
            if let Some((window_drop::Spot::Edge(target, edge), _)) = drag.spot
                && target == id
            {
                hovered = Some(edge);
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
        let edges = win.split_targets(false)?;
        let index = |edge: Edge| edges.iter().position(|other| *other == edge);
        let held = match (
            self.chosen_edge(id).and_then(index),
            hovered.and_then(index),
        ) {
            (Some(chosen), _) => Held::Chosen(chosen),
            (None, Some(over)) => Held::Holding(over, delay),
            (None, None) => Held::None,
        };
        Some(edge_spots(edges.map(Edge::spot), held).into())
    }
}

impl Edge {
    /// The room left for a spot at each side and at the top and bottom, and
    /// how far it rests from the edge.
    fn room(self) -> (f32, f32, f32) {
        let (space_x, space_y) = card_margins(self.area);
        (space_x, space_y, 8_f32.min(space_x / 5.).min(space_y / 5.))
    }

    /// Where holding counts: around the spot at rest, and on to the edge of
    /// the document, which is where a pointer thrown at the edge stops.
    pub(in crate::app) fn bounds(self) -> Rectangle {
        let area = self.area;
        let (space_x, space_y, pad) = self.room();
        let first = self.side == Pane::First;
        if self.orientation == SplitOrientation::Vertical {
            let width = pad + (space_x - 2. * pad).min(104.);
            let height = (area.height * 0.5).clamp(80., 264.);
            Rectangle {
                x: area.x + if first { 0. } else { area.width - width },
                y: area.center_y() - height / 2.,
                width,
                height,
            }
        } else {
            let width = (area.width * 0.42).clamp(100., 296.);
            let height = pad + (space_y - 2. * pad).min(58.).min(area.height * 0.20);
            Rectangle {
                x: area.center_x() - width / 2.,
                y: area.y + if first { 0. } else { area.height - height },
                width,
                height,
            }
        }
    }

    /// Whether a pointer at `at` holds on this spot, the very edge of the
    /// document included.
    fn takes(self, at: Point) -> bool {
        let hit = self.bounds();
        (hit.x..=hit.x + hit.width).contains(&at.x) && (hit.y..=hit.y + hit.height).contains(&at.y)
    }

    fn spot(self) -> ui::edge_spots::Spot {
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
        ui::edge_spots::Spot {
            rest: self.rest(),
            half: self.half(),
            symbol,
            name,
        }
    }

    /// The spot at rest, within where holding on it counts.
    pub(in crate::app) fn rest(self) -> Rectangle {
        let (_, _, pad) = self.room();
        let hit = self.bounds();
        let first = self.side == Pane::First;
        if self.orientation == SplitOrientation::Vertical {
            let (width, height) = (hit.width - pad, hit.height.min(120.));
            Rectangle {
                x: hit.x + if first { pad } else { 0. },
                y: hit.center_y() - height / 2.,
                width,
                height,
            }
        } else {
            let (width, height) = (hit.width.min(200.), (hit.height - pad).min(46.));
            Rectangle {
                x: hit.center_x() - width / 2.,
                y: if first {
                    hit.y + pad
                } else {
                    hit.y + hit.height - pad - height
                },
                width,
                height,
            }
        }
    }

    /// The spot once chosen: its half of the document, less a margin.
    pub(in crate::app) fn half(self) -> Rectangle {
        let mut half = self.area;
        match self.orientation {
            SplitOrientation::Vertical => {
                half.width = (half.width - ui::resize::HANDLE_WIDTH) / 2.;
                if self.side == Pane::Second {
                    half.x += half.width + ui::resize::HANDLE_WIDTH;
                }
            }
            SplitOrientation::Horizontal => {
                half.height /= 2.;
                if self.side == Pane::Second {
                    half.y += half.height;
                }
            }
        }
        half.shrink(8.)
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
