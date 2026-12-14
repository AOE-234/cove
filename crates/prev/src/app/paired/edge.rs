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
        self.tab == tab && Some(self.edge) == edge && now >= self.deadline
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
    pub(super) fn edge_companion(&self, carried: DocId) -> Option<DocId> {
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

    pub(in crate::app) fn split_edge(&self, at: Point, image: bool) -> Option<Edge> {
        let tab = self.active_tab();
        if self.comparison_state.is_some() || !tab.can_choose() || self.settings_open {
            return None;
        }
        let Content::Document(d) = &tab.content else {
            return None;
        };
        let measured = if let Some(pdf) = tab.reading_pdf() {
            pdf.split_drop_area(at, image)?
        } else if let Some(md) = &d.markdown {
            md.drop_area()
        } else {
            d.images.as_ref()?.drop_area()
        };
        let top = self
            .strip
            .bounds
            .get()
            .map_or(self.title_bar, |row| row.y + row.height)
            .max(54.);
        let area = measured.intersection(&Rectangle {
            x: 0.,
            y: top,
            width: self.size.width,
            height: self.size.height - top,
        })?;
        if !area.contains(at) || area.width < 320. || area.height < 160. {
            return None;
        }
        let x = at.x - area.x;
        let y = at.y - area.y;
        let left = if tab.reading_pdf().is_some() {
            (pdf_window::PAGES_REVEAL_WIDTH - area.x).max(0.)
        } else {
            0.
        };
        let candidates = [
            (x, area.width, left, SplitOrientation::Vertical, Pane::First),
            (
                area.width - x,
                area.width,
                0.,
                SplitOrientation::Vertical,
                Pane::Second,
            ),
            (
                y,
                area.height,
                0.,
                SplitOrientation::Horizontal,
                Pane::First,
            ),
            (
                area.height - y,
                area.height,
                0.,
                SplitOrientation::Horizontal,
                Pane::Second,
            ),
        ];
        let (_, _, _, orientation, side) = candidates
            .into_iter()
            .filter(|(distance, length, inset, ..)| {
                *distance <= inset + (length * 0.075).clamp(40., 80.)
            })
            .min_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)))?;
        Some(Edge {
            owner: tab.id,
            orientation,
            side,
            area,
        })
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

    pub(in crate::app) fn side_preview(&self, id: window::Id) -> Option<Element<'_, Message>> {
        let win = &self.windows[&id];
        let edge = if let Some(hold) = win.file_split {
            if !hold.visible {
                return None;
            }
            hold.edge
        } else {
            let drag = self.window_drop.as_ref()?;
            let window_drop::Over::Edge(target, edge) = drag.over? else {
                return None;
            };
            if id != target || drag.cancelled || !drag.chosen {
                return None;
            }
            edge
        };
        if win.active_tab().id != edge.owner || win.settings_open || win.comparison_state.is_some()
        {
            return None;
        }
        Some(edge_preview(edge))
    }
}

fn edge_preview(edge: Edge) -> Element<'static, Message> {
    use iced::widget::{container, text};
    use ui::reading as bar;
    let label = "Release to split";
    let hint = container(
        text(label)
            .size(13)
            .font(bar::name_font())
            .style(|t| text::Style {
                color: Some(bar::active_ink(t)),
            }),
    )
    .padding([7, 12])
    .style(bar::menu_surface);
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
    let half = container(hint)
        .center_x(slot.width - 16.)
        .center_y(slot.height - 16.)
        .style(move |t| {
            container::Style::default()
                .background(bar::selection_fill(t).scale_alpha(0.6))
                .border(iced::border::rounded(12).width(2.).color(bar::accent(t)))
        });
    container(half)
        .padding(iced::Padding::default().left(slot.x + 8.).top(slot.y + 8.))
        .width(Fill)
        .height(Fill)
        .into()
}
