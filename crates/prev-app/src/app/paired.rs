//! Two existing tabs, one set of commands. The window's active tab owns the
//! keyboard, toolbar, save and page commands exactly as it does alone.
use super::*;
pub mod chooser;
pub mod edge;
mod row;
mod zoom;
pub use chooser::{Choice, ComparisonState, Ticket};
#[cfg(headless)]
pub use edge::TEST_EDGE_TIME;
pub use edge::{Edge, Hold, edge_now};
use prev::pdf::viewer::PdfMessage;
use prev::pdf::window::{Comparison, PaneAction};
use prev::ui::reading::controls::{LinkedScroll, Pane, Rate};
use ui::resize::Drag;
pub(super) use zoom::bar_zoom;

fn passive_view(message: &pdf_window::Message) -> bool {
    matches!(
        message,
        pdf_window::Message::Reading(ReadingControl::ZoomBlocked)
            | pdf_window::Message::Viewer(
                PdfMessage::ViewChanged(_)
                    | PdfMessage::UserViewChanged(_)
                    | PdfMessage::CanvasView(_)
                    | PdfMessage::Zoom(_)
                    | PdfMessage::DeviceScale(_)
                    | PdfMessage::ScrollBy { .. }
            )
    )
}

/// The least a pane gets of a wide enough window, filled or not.
const MIN_PANE: f32 = 180.;

#[derive(Clone, Copy, Debug)]
pub struct Pair {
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

    pub fn other(&self, doc: DocId) -> Option<DocId> {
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

    pub(super) fn reading_pdf(&self) -> Option<&PdfWindow> {
        let Content::Document(d) = &self.content else {
            return None;
        };
        d.pdf.as_deref().filter(|p| !p.is_image_mode())
    }
}

impl Window {
    // The passive tab must have its rate before the very next wheel
    // event, including when a reload just replaced either viewer.
    fn sync_pair_scrolling(&mut self, pair: Pair) {
        for tab in &mut self.tabs {
            if pair.docs.contains(&tab.id)
                && let Content::Document(document) = &mut tab.content
                && let Some(reading) = document.reading_mut()
            {
                reading.linked = pair.scroll;
                reading.pane = if tab.id == pair.docs[0] {
                    Pane::First
                } else {
                    Pane::Second
                };
            }
        }
    }

    /// An event from a closed menu or a tab that lost focus must not
    /// change another pair's rates.
    pub fn set_pane_speed(&mut self, doc: DocId, side: Pane, rate: Rate) {
        if self.active_tab().id != doc {
            return;
        }
        match &mut self.comparison_state {
            Some(ComparisonState::Choosing(c)) if c.ticket.owner == doc && c.scroll.enabled => {
                c.scroll.rates[side as usize] = rate;
            }
            Some(ComparisonState::Paired(pair)) if pair.linked(doc) => {
                pair.scroll.rates[side as usize] = rate;
                let pair = *pair;
                self.sync_pair_scrolling(pair);
            }
            _ => {}
        }
    }

    // Linking changes no tabs, focus, or pane geometry. Keep the initiating
    // menu open so the two new speed controls are immediately usable.
    pub fn toggle_pair_link(&mut self, doc: DocId) {
        if self.active_tab().id != doc {
            return;
        }
        match &mut self.comparison_state {
            Some(ComparisonState::Choosing(c)) if c.ticket.owner == doc => {
                c.scroll.enabled ^= true;
            }
            Some(ComparisonState::Paired(pair)) if pair.docs.contains(&doc) => {
                pair.scroll.enabled ^= true;
                let pair = *pair;
                self.sync_pair_scrolling(pair);
            }
            _ => {}
        }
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
                && self
                    .active_tab()
                    .reading_pdf()
                    .is_some_and(|p| p.viewer().is_some() && p.can_show_beside())
                && self.neighbor(self.active_tab().id).is_some())
    }

    pub fn comparison(&self, id: window::Id) -> Option<Comparison<'_>> {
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
            pointed: &self.pointed,
            send: Box::new(move |action| ui::Outside::new(Message::Pair(id, doc, other, action))),
        })
    }

    // A newly built scroller, including one recovered from the per-tab stash,
    // must start at the live reading place, not its earlier hidden offset.
    fn set_pair(&mut self, next: Option<Pair>) {
        let previous = self.pair();
        self.pointed.forget();
        self.comparison_state = next.map(ComparisonState::Paired);
        if let Some(pair) = next {
            self.sync_pair_scrolling(pair);
            self.strip.show_active();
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
        self.file_split = None;
        if self
            .tabs
            .iter()
            .any(|t| t.id == old && t.reading_pdf().is_some())
        {
            self.previous_pdf = Some(old);
        }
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
    /// Only the active tab has a More menu, even in a comparison.
    pub(super) fn sync_pairing(&mut self) {
        for window in self.windows.values_mut() {
            let Some(tab) = window.tabs.get(window.active) else {
                continue;
            };
            // The active document decides the controls in a mixed window.
            if window.kind != Kind::Single
                && let kind @ (Kind::Reading | Kind::Viewer) = Kind::of(&tab.content)
            {
                window.kind = kind;
            }
            let split = window.comparison_state.map(ComparisonState::orientation);
            let pair = window.pair();
            let pairing = prev::pdf::window::Pairing {
                available: window.can_compare(),
                paired: pair.is_some(),
            };
            if let Some(pair) = pair {
                window.sync_pair_scrolling(pair);
            }
            let hand = window.toolbar_hand();
            let choosing = window.choosing();
            let active = window.active_tab().id;
            let device_scale = window.device_scale;
            // An inactive pane has its peer's divider and scroll bars.
            // Clear both when the comparison ends.
            for tab in &mut window.tabs {
                let Content::Document(document) = &mut tab.content else {
                    continue;
                };
                let orientation = if tab.id == active {
                    split
                } else {
                    pair.filter(|p| p.docs.contains(&tab.id))
                        .map(|p| p.orientation)
                };
                let selects = document.selects_text();
                let (reading, reference) = if let Some(pdf) = &mut document.pdf {
                    if tab.id == active {
                        pdf.pairing = pairing;
                    }
                    let reference = pdf.split_view_active();
                    (&mut pdf.reading, reference)
                } else if let Some(md) = &mut document.markdown {
                    let reference = md.split_on();
                    (&mut md.reading, reference)
                } else if let Some(image) = &mut document.images {
                    let reference = image.split_view_active();
                    (&mut image.reading, reference)
                } else {
                    continue;
                };
                reading.comparison = orientation;
                reading.device_scale = device_scale;
                // A passive page's scroller takes presses to pan, not to
                // select text. A pan under way stays one.
                let pans = hand
                    || prev_chrome::page_area::pan_command(window.modifiers)
                    || (reading.viewport_hand.is_some()
                        && winit::platform::scroll_touch::button_down());
                let passive = tab.id != active && orientation.is_some();
                reading.viewport_hand = (passive && (pans || !selects)).then_some(hand);
                reading.paired = pair.is_some_and(|p| p.docs.contains(&tab.id));
                if let Some(c) = choosing.filter(|c| c.ticket.owner == tab.id) {
                    reading.linked = c.scroll;
                    reading.pane = if c.empty_first {
                        Pane::Second
                    } else {
                        Pane::First
                    };
                } else if !reading.paired && !reference {
                    reading.linked = LinkedScroll::default();
                    reading.pane = Pane::First;
                }
                if tab.id != active || (orientation.is_none() && !reference) {
                    reading.split_options = false;
                }
                if let Some(image) = &mut document.images {
                    image.sync_reading();
                }
            }
        }
    }

    pub(super) fn own_split_edge(
        &self,
        id: window::Id,
        doc: DocId,
        at: iced::Point,
    ) -> Option<Edge> {
        self.settings.edge_split_delay.duration()?;
        let win = self.windows.get(&id)?;
        win.edge_companion(doc)?;
        win.split_edge(at, false)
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

    /// Shows two files opened together from Start side by side:
    /// `second` joins `first`'s window if it is open elsewhere. When either
    /// cannot share a pane they stay as tabs.
    pub(super) fn pair_opened(&mut self, first: DocId, second: DocId) -> Task<Message> {
        // Two photos already in one photo tab cannot face each other.
        if first == second {
            return Task::none();
        }
        let Some((id, _)) = self.locate(first) else {
            return Task::none();
        };
        if self.quit_in_progress() || self.window_busy(id) {
            return Task::none();
        }
        let moved = match self.locate(second) {
            Some((source, _)) if source != id && self.can_move_tab(second) => {
                self.move_tab(second, tab_move::Destination::Companion(id))
            }
            _ => Task::none(),
        };
        let win = &self.windows[&id];
        let shares = |doc| win.tabs.iter().any(|t| t.id == doc && t.can_share_pane());
        if !shares(first) || !shares(second) {
            return moved;
        }
        let select = self.select(id, first);
        let open = self.wake_session_tab(second);
        let orientation = self.settings.split_orientation;
        self.windows.get_mut(&id).unwrap().set_pair(Some(Pair {
            docs: [first, second],
            orientation,
            ratio: 0.5,
            drag_start: None,
            scroll: LinkedScroll::default(),
        }));
        Task::batch([moved, select, open])
    }

    /// Brings the page beside into use, with nothing on it chosen yet.
    fn use_page(&mut self, id: window::Id, doc: DocId) -> Task<Message> {
        let select = self.select(id, doc);
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.choose_nothing();
        } else if let Some(image) = self.images_mut(doc) {
            image.choose_nothing();
        }
        if let Some(window) = self.windows.get(&id) {
            window.pointed.ignore_held_key();
        }
        select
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
        if pair.other(active) != Some(other) {
            return Task::none();
        }
        if let PaneAction::Peer(msg) = action {
            return self.peer_message(id, active, other, *msg);
        }
        if win.active_tab().id != active {
            return Task::none();
        }
        if self.window_busy_for_split(id, matches!(action, PaneAction::Swap))
            || self.quit_in_progress()
        {
            return Task::none();
        }
        match action {
            PaneAction::Activate => return self.use_page(id, other),
            PaneAction::Context { at, image } => return self.peer_context(id, other, at, image),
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
                        let min = (MIN_PANE / width).clamp(0.25, 0.5);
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
            window.pointed.forget();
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
