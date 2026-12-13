//! Two existing tabs, one set of commands. The window's active tab owns the
//! keyboard, toolbar, save and page commands exactly as it does alone.
use super::*;
mod chooser;
mod edge;
pub(super) use edge::Edge;
pub(super) use chooser::{Choice, ComparisonState, Ticket};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev::pdf::window::{Comparison, PaneAction};
use prev::ui::reading::controls::{LinkedScroll, Pane, Rate};
use ui::resize::Drag;

#[derive(Clone, Copy, Debug)]
pub(super) struct Pair {
    docs: [DocId; 2],
    orientation: settings::SplitOrientation,
    ratio: f32,
    drag_start: Option<f32>,
    scroll: LinkedScroll,
}

impl Pair {
    pub(super) fn linked(&self, doc: DocId) -> bool {
        self.scroll.enabled && self.docs.contains(&doc)
    }

    pub(super) fn other(&self, doc: DocId) -> Option<DocId> {
        let [a, b] = self.docs;
        if a == doc {
            Some(b)
        } else if b == doc {
            Some(a)
        } else {
            None
        }
    }
}

impl Tab {
    fn compare_candidate(&self) -> bool {
        match &self.content {
            Content::Document(d) if matches!(d.kind, Ok(Some(FileKind::Pdf))) => {
                d.pdf.as_deref().is_none_or(PdfWindow::can_show_beside)
            }
            _ => false,
        }
    }

    fn reading_pdf(&self) -> Option<&PdfWindow> {
        let Content::Document(d) = &self.content else {
            return None;
        };
        d.pdf.as_deref().filter(|p| !p.is_image_mode())
    }
}

impl Window {
    // The passive tab must have its rate before the very next wheel
    // event. Only visit both viewers when a pair or its settings change.
    fn sync_pair_scrolling(&mut self, pair: Pair) {
        for tab in &mut self.tabs {
            if pair.docs.contains(&tab.id)
                && let Content::Document(document) = &mut tab.content
                && let Some(pdf) = &mut document.pdf
            {
                pdf.reading.linked = pair.scroll;
                pdf.reading.pane = if tab.id == pair.docs[0] {
                    Pane::First
                } else {
                    Pane::Second
                };
            }
        }
    }

    /// An event from a closed menu or a tab that lost focus must not
    /// change another pair's rates.
    pub(super) fn set_pane_speed(&mut self, doc: DocId, side: Pane, rate: Rate) {
        if self.active_tab().id == doc
            && let Some(mut pair) = self.pair().filter(|p| p.linked(doc))
        {
            pair.scroll.rates[side as usize] = rate;
            self.comparison_state = Some(ComparisonState::Paired(pair));
            self.sync_pair_scrolling(pair);
        }
    }

    // Linking changes no tabs, focus, or pane geometry. Keep the initiating
    // menu open so the two new speed controls are immediately usable.
    pub(super) fn toggle_pair_link(&mut self, doc: DocId) {
        let Some(mut pair) = self.pair() else { return };
        if self.active_tab().id != doc || !pair.docs.contains(&doc) {
            return;
        }
        if !pair.scroll.enabled
            && !pair.docs.iter().all(|&id| {
                self.live_pair_candidate(id)
                    .and_then(PdfWindow::viewer)
                    .is_some_and(PdfViewer::can_link)
            })
        {
            self.active_tab_mut().notice = Some(prev::fl!("pair-continuous"));
            return;
        }
        pair.scroll.enabled ^= true;
        self.comparison_state = Some(ComparisonState::Paired(pair));
        self.sync_pair_scrolling(pair);
    }

    fn live_pair_candidate(&self, doc: DocId) -> Option<&PdfWindow> {
        let pdf = self.tabs.iter().find(|t| t.id == doc)?.reading_pdf()?;
        (pdf.viewer().is_some() && pdf.can_show_beside()).then_some(pdf)
    }

    fn available(&self, doc: DocId) -> bool {
        self.tabs
            .iter()
            .any(|tab| tab.id == doc && tab.compare_candidate())
    }

    fn neighbor(&self, doc: DocId) -> Option<DocId> {
        let other = self.active_tab().id;
        if other != doc {
            return self.available(other).then_some(other);
        }
        self.previous_pdf
            .filter(|&prev| prev != doc && self.available(prev))
            .or_else(|| {
                self.tabs
                    .iter()
                    .rev()
                    .find(|t| t.id != doc && t.compare_candidate())
                    .map(|t| t.id)
            })
    }

    pub(super) fn can_compare(&self) -> bool {
        self.comparison_state.is_some()
            || (self.tabs.len() > 1
                && self.kind == Kind::Reading
                && self
                    .active_tab()
                    .reading_pdf()
                    .is_some_and(|p| p.viewer().is_some() && p.can_show_beside())
                && self.neighbor(self.active_tab().id).is_some())
    }

    pub(super) fn linkable_pair(&self) -> bool {
        self.pair().is_some_and(|p| {
            p.docs
                .iter()
                .all(|&id| self.live_pair_candidate(id).is_some())
        })
    }

    pub(super) fn comparison(&self, id: window::Id) -> Option<Comparison<'_>> {
        let pair = self.pair()?;
        let doc = self.active_tab().id;
        let other = pair.other(doc)?;
        self.live_pair_candidate(doc)?;
        Some(Comparison {
            orientation: pair.orientation,
            peer: self.live_pair_candidate(other)?,
            left_active: pair.docs[0] == doc,
            ratio: pair.ratio,
            linked: pair.scroll.enabled,
            send: Box::new(move |action| ui::Outside::new(Message::Pair(id, doc, other, action))),
        })
    }

    // A newly built scroller, including one recovered from the per-tab stash,
    // must start at the live reading place, not its earlier hidden offset.
    fn set_pair(&mut self, next: Option<Pair>) {
        let previous = self.pair();
        self.comparison_state = next.map(ComparisonState::Paired);
        if let Some(pair) = next {
            self.sync_pair_scrolling(pair);
        }
        let active = self.active_tab().id;
        for tab in &mut self.tabs {
            let remains = next.is_some_and(|p| p.docs.contains(&tab.id));
            if !remains && !previous.is_some_and(|p| p.docs.contains(&tab.id)) {
                continue;
            }
            if let Content::Document(d) = &mut tab.content
                && let Some(pdf) = d.pdf.as_mut()
            {
                if !remains {
                    pdf.reading.comparison = None;
                    pdf.reading.linked = LinkedScroll::default();
                    pdf.reading.pane = Pane::First;
                    pdf.pairing = Default::default();
                }
                pdf.carry_place();
                pdf.set_tab_active(tab.id == active || remains);
            }
        }
    }

    pub(super) fn selected_in_pair(&mut self, old: DocId) {
        self.previous_pdf = Some(old);
        if self.choosing().is_some() {
            self.set_pair(None);
        }
        let Some(mut pair) = self.pair() else { return };
        let now = self.active_tab().id;
        if pair.other(now).is_none() {
            let Some(at) = pair.docs.iter().position(|d| *d == old) else {
                self.set_pair(None);
                return;
            };
            pair.docs[at] = now;
            pair.scroll = LinkedScroll::default();
        }
        pair.drag_start = None;
        self.set_pair(Some(pair));
    }

    /// A partner can close, move, reload or enter a same-document split
    /// without going through ordinary tab selection.
    pub(super) fn check_pair(&mut self) {
        if let Some(choose) = self.choosing()
            && (choose.ticket.owner != self.active_tab().id || !self.active_tab().can_share_pane())
        {
            self.set_pair(None);
        }
        if let Some(pair) = self.pair()
            && (pair.other(self.active_tab().id).is_none()
                || pair
                    .docs
                    .iter()
                    .any(|&id| !self.tabs.iter().any(|t| t.id == id && t.can_share_pane())))
        {
            self.set_pair(None);
        }
    }
}

impl Prev {
    /// Only the active tab owns a More menu, even in a comparison.
    pub(super) fn sync_pairing(&mut self) {
        for window in self.windows.values_mut() {
            let Some(tab) = window.tabs.get(window.active) else {
                continue;
            };
            // An explicit split can bring another reader format into this window.
            // Subsequent drops and opens follow the front document.
            if window.kind != Kind::Single
                && let kind @ (Kind::Reading | Kind::Viewer) = Kind::of(&tab.content)
            {
                window.kind = kind;
            }
            let split = window.comparison_state.map(ComparisonState::orientation);
            let pairing = prev::pdf::window::Pairing {
                available: window.can_compare(),
                paired: window.pair().is_some(),
                linkable: window.linkable_pair(),
                linked: window.pair().is_some_and(|pair| pair.linked(tab.id)),
            };
            if let Content::Document(document) = &mut window.active_tab_mut().content {
                if let Some(pdf) = &mut document.pdf {
                    if !pairing.paired && !pdf.split_view_active() {
                        pdf.reading.linked = LinkedScroll::default();
                        pdf.reading.pane = Pane::First;
                    }
                    pdf.pairing = pairing;
                    pdf.reading.comparison = split;
                }
                if let Some(md) = &mut document.markdown {
                    md.reading.comparison = split;
                }
                if let Some(image) = &mut document.images {
                    image.reading.comparison = split;
                }
            }
        }
    }

    pub(super) fn tab_destination(&self, id: window::Id, area: Size) -> Element<'_, Message> {
        use iced::widget::{container, row, space, stack, text};
        use ui::reading as bar;
        let win = &self.windows[&id];
        if win.choosing().is_some() {
            return pdf_window::new_window_overlay(area);
        }
        let Some(drag) = win
            .strip
            .dragging()
            .filter(|d| d.pulled && area.width >= 480. && win.edge_companion(d.doc).is_some())
        else {
            return pdf_window::new_window_overlay(area);
        };
        if let Some(left) = self.pair_drop(id, drag.doc, drag.at) {
            let side = if left { Pane::First } else { Pane::Second };
            return edge::edge_preview(side, true, area);
        }
        let width = edge_width(area.width);
        let side = |left| {
            let label = if left {
                prev::fl!("pair-drop-left")
            } else {
                prev::fl!("pair-drop-right")
            };
            let name = text(label)
                .size(12)
                .align_x(iced::Center)
                .font(bar::name_font())
                .style(|t| text::Style {
                    color: Some(bar::ink(t)),
                });
            let panel = container(name)
                .padding(6)
                .center_x(Fill)
                .center_y(Fill)
                .style(|t| {
                    container::Style::default()
                        .background(bar::menu_fill(t))
                        .border(iced::border::rounded(14).width(1.).color(bar::hairline(t)))
                });
            container(panel)
                .width(width)
                .height(Fill)
                .padding(iced::Padding {
                    top: 32.,
                    bottom: 14.,
                    left: 8.,
                    right: 8.,
                })
        };
        let middle: Element<'_, Message> = pdf_window::new_window_overlay(area);
        stack![
            middle,
            row![side(true), space().width(Fill), side(false)]
                .height(Fill)
                .width(Fill)
        ]
        .into()
    }

    pub(super) fn pair_drop(&self, id: window::Id, doc: DocId, at: iced::Point) -> Option<bool> {
        let win = self.windows.get(&id)?;
        let strip = win.strip.bounds.get()?;
        if win.size.width < 480.
            || at.y < strip.y + strip.height + 32.
            || !self.over_own_page(id, doc, at)
        {
            return None;
        }
        let reach = edge_width(win.size.width);
        let left = if at.x < reach {
            true
        } else if at.x >= win.size.width - reach {
            false
        } else {
            return None;
        };
        win.edge_companion(doc)?;
        Some(left)
    }

    pub(super) fn compare(&mut self, id: window::Id, doc: DocId, left: bool) -> Task<Message> {
        let Some(win) = self.windows.get(&id) else {
            return Task::none();
        };
        let Some(other) = win.neighbor(doc) else {
            return Task::none();
        };
        if self.window_busy(id)
            || win.live_pair_candidate(doc).is_none()
            || !win.available(other)
            || self.quit_in_progress()
        {
            return Task::none();
        }
        let docs = if left { [doc, other] } else { [other, doc] };
        let select = self.select(id, doc);
        let open = self.wake_session_tab(other);
        self.windows.get_mut(&id).unwrap().set_pair(Some(Pair {
            docs,
            orientation: settings::SplitOrientation::Vertical,
            ratio: 0.5,
            drag_start: None,
            scroll: LinkedScroll::default(),
        }));
        Task::batch([select, open])
    }

    pub(super) fn pair_action(
        &mut self,
        id: window::Id,
        active: DocId,
        other: DocId,
        action: PaneAction,
    ) -> Task<Message> {
        let Some(win) = self.windows.get(&id) else {
            return Task::none();
        };
        let Some(mut pair) = win.pair() else {
            return Task::none();
        };
        if win.active_tab().id != active || pair.other(active) != Some(other) {
            return Task::none();
        }
        if let PaneAction::Peer(msg) = action {
            // The passive canvas receives viewport changes, never a second
            // keyboard or annotation command stream.
            if matches!(
                &*msg,
                pdf_window::Message::Reading(ReadingControl::Blocked | ReadingControl::Unlock)
                    | pdf_window::Message::Viewer(
                        PdfMessage::ViewChanged(_)
                            | PdfMessage::UserViewChanged(_)
                            | PdfMessage::CanvasView(_)
                            | PdfMessage::Zoom(_)
                            | PdfMessage::DeviceScale(_)
                            | PdfMessage::ScrollBy { .. }
                            | PdfMessage::Pan { .. }
                    )
            ) {
                return self.update_inner(Message::Pdf(other, *msg));
            }
            return Task::none();
        }
        if self.window_busy(id) || self.quit_in_progress() {
            return Task::none();
        }
        match action {
            PaneAction::Activate => return self.select(id, other),
            PaneAction::Done => {
                let place = self.preserve_view(active);
                self.windows.get_mut(&id).unwrap().set_pair(None);
                return place;
            }
            PaneAction::Swap => {
                // Keep the active document, edit destination and each pane's width.
                pair.docs.swap(0, 1);
                pair.ratio = 1. - pair.ratio;
                pair.scroll.rates.swap(0, 1);
                pair.drag_start = None;
            }
            PaneAction::Link => {
                self.windows.get_mut(&id).unwrap().toggle_pair_link(active);
                return Task::none();
            }
            PaneAction::Resize(Drag::Started) => pair.drag_start = Some(pair.ratio),
            PaneAction::Resize(Drag::Ended) => pair.drag_start = None,
            PaneAction::Resize(Drag::Moved(dx)) => {
                if let Some(start) = pair.drag_start {
                    let width: f32 = if let Some(length) = win.companion_length() {
                        length
                    } else {
                        pair.docs
                            .iter()
                            .filter_map(|&doc| {
                                win.live_pair_candidate(doc)?.viewer().map(|v| {
                                    if pair.orientation == settings::SplitOrientation::Vertical {
                                        v.view.width
                                    } else {
                                        v.view.height
                                    }
                                })
                            })
                            .sum()
                    };
                    if dx.is_finite() && width > 1.0 {
                        let min = (180. / width).clamp(0.25, 0.5);
                        pair.ratio = (start + dx / width).clamp(min, 1. - min);
                    }
                }
            }
            PaneAction::Peer(_) => unreachable!(),
        }
        let swap = matches!(action, PaneAction::Swap);
        let window = self.windows.get_mut(&id).unwrap();
        window.comparison_state = Some(ComparisonState::Paired(pair));
        if swap {
            window.sync_pair_scrolling(pair);
            Task::batch([self.preserve_view(active), self.preserve_view(other)])
        } else {
            Task::none()
        }
    }

    pub(super) fn linked_y(&self, from: DocId) -> Option<f32> {
        let (id, _) = self.locate(from)?;
        let win = &self.windows[&id];
        win.pair().filter(|p| p.linked(from))?;
        let viewer = win.live_pair_candidate(from)?.viewer()?;
        viewer.can_link().then_some(viewer.view.y)
    }

    pub(super) fn follow_scroll(&mut self, from: DocId, before: f32) -> Task<Message> {
        let Some((id, _)) = self.locate(from) else {
            return Task::none();
        };
        let win = &self.windows[&id];
        let Some(pair) = win.pair() else {
            return Task::none();
        };
        let Some(to) = pair.other(from).filter(|_| pair.scroll.enabled) else {
            return Task::none();
        };
        let Some(source) = win.live_pair_candidate(from).and_then(PdfWindow::viewer) else {
            return Task::none();
        };
        let Some(pdf) = win.live_pair_candidate(to) else {
            return Task::none();
        };
        if pdf.is_typing()
            || pdf.blocks_title_bar_drag()
            || pdf
                .viewer()
                .is_some_and(|v| v.is_dragging_selection() || v.panning() || v.eraser_active())
        {
            return Task::none();
        }
        let Some(follower) = pdf.viewer() else {
            return Task::none();
        };
        let side = if from == pair.docs[0] {
            Pane::First
        } else {
            Pane::Second
        };
        let Some(dy) = source.linked_delta(
            before,
            follower,
            side,
            pair.scroll,
            self.settings.linked_scroll_mode,
        ) else {
            return Task::none();
        };
        // An explicit scroll operation produces ViewChanged, not a second
        // user input. Bypass the event dispatcher to prevent a feedback loop.
        self.with_pdf(to, |pdf| {
            pdf.update(pdf_window::Message::Viewer(PdfMessage::ScrollBy {
                dx: 0.,
                dy,
            }))
        })
    }
}

fn edge_width(width: f32) -> f32 {
    (width * 0.19).clamp(86., 196.)
}
