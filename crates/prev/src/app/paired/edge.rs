//! One file dropped on a side follows the same chooser and ownership checks
//! as Side by Side. A side never means "insert these pages".
use super::*;
use iced::Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct Edge {
    owner: DocId,
    side: Pane,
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

    pub(in crate::app) fn split_edge(&self, at: Point, image: bool) -> Option<Edge> {
        let tab = self.active_tab();
        let width = self.size.width;
        if self.comparison_state.is_some()
            || !tab.can_choose()
            || self.settings_open
            || width < 480.
            || !iced::Rectangle::new(Point::ORIGIN, self.size).contains(at)
            || at.y
                < self
                    .strip
                    .bounds
                    .get()
                    .map_or(54., |b| b.y + b.height)
                    .max(54.)
        {
            return None;
        }
        let reach = (width * 0.075).clamp(40., 80.);
        let mut left = reach;
        if let Some(pdf) = tab.reading_pdf() {
            // Keep Finder's outermost left edge for revealing Pages. The
            // whole rail (including its end caps) and both canvas cards win.
            left += pdf.split_drop_left_edge(at, image)?;
        }
        let side = if at.x <= left {
            Pane::First
        } else if at.x >= width - reach {
            Pane::Second
        } else {
            return None;
        };
        Some(Edge {
            owner: tab.id,
            side,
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
        left: bool,
    ) -> Task<Message> {
        let window = &self.windows[&id];
        let Some(other) = window.edge_companion(carried) else {
            return Task::none();
        };
        let owner = window.active_tab().id;
        let side = if left == (other == carried) {
            Pane::First
        } else {
            Pane::Second
        };
        self.open_on_side(id, Edge { owner, side }, Choice::Tab(other))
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
        let Some(open) = self.show_split(edge.owner, Some(settings::SplitOrientation::Vertical))
        else {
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
        let (edge, ready) = if let Some(file) = win.file_split {
            (file, true)
        } else {
            let drag = self.window_drop.as_ref()?;
            let window_drop::Over::Edge(target, edge) = drag.over? else {
                return None;
            };
            if id != target || drag.cancelled {
                return None;
            }
            (edge, drag.chosen)
        };
        if win.active_tab().id != edge.owner || win.settings_open {
            return None;
        }
        let (top, area) = self.page_area(id)?;
        Some(
            iced::widget::container(edge_preview(edge.side, ready, area))
                .padding(iced::Padding::default().top(top.max(54.)))
                .width(Fill)
                .height(Fill)
                .into(),
        )
    }
}

pub(super) fn edge_preview(side: Pane, ready: bool, area: Size) -> Element<'static, Message> {
    use iced::widget::{container, text};
    use ui::reading as bar;
    let label = if ready {
        "Release to split"
    } else {
        "Hold to split"
    };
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
    let half = container(hint)
        .center_x((area.width / 2. - 12.).max(0.))
        .center_y(Fill)
        .style(move |t| {
            container::Style::default()
                .background(bar::selection_fill(t).scale_alpha(0.6))
                .border(
                    iced::border::rounded(12)
                        .width(if ready { 2. } else { 1. })
                        .color(bar::accent(t)),
                )
        });
    container(half)
        .padding(8)
        .width(Fill)
        .height(Fill)
        .align_x(if side == Pane::First {
            iced::Left
        } else {
            iced::Right
        })
        .into()
}
