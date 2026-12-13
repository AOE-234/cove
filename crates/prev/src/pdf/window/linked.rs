//! Shared by a pair of PDF tabs and a second view of one PDF.
//! Only the current gesture is transferred. Changing zoom, rates or layout
//! cannot pull a resting document towards an obsolete absolute offset.
use super::*;
use crate::ui::reading::controls::{LinkedScroll, Pane};
use prev_store::settings::LinkedScrollMode;

impl PdfViewer {
    pub fn can_link(&self) -> bool {
        self.mode == ViewMode::Continuous && self.view.height > 1. && self.page_count() > 0
    }

    /// The centre's page and fraction. Include the gap up to the next page
    /// in the interval so the mapping stays continuous between pages.
    fn page_fraction(&self, y: f32) -> Option<f64> {
        let mid = y + self.view.height / 2.;
        let mut start = 0;
        let mut end = self.page_count();
        while start + 1 < end {
            let index = (start + end) / 2;
            if self.layout.page_area(index)?.y <= mid {
                start = index;
            } else {
                end = index;
            }
        }
        let (top, height) = self.page_span(start)?;
        Some(start as f64 + f64::from(mid - top) / f64::from(height))
    }

    fn page_span(&self, index: usize) -> Option<(f32, f32)> {
        let page = self.layout.page_area(index)?;
        let height = self
            .layout
            .page_area(index + 1)
            .map_or(page.height, |next| next.y - page.y);
        (height > 0.).then_some((page.y, height))
    }

    /// `before` is measured on the source before it handled real input.
    /// Use actual, clamped movement and never accumulate a debt at either end.
    pub fn linked_delta(
        &self,
        before: f32,
        follower: &Self,
        source: Pane,
        link: LinkedScroll,
        mode: LinkedScrollMode,
    ) -> Option<f32> {
        if !link.enabled
            || !self.can_link()
            || !follower.can_link()
            || follower.locks.vertical
            || before == self.view.y
            || !before.is_finite()
        {
            return None;
        }
        let ratio = link.ratio(source);
        let target = match mode {
            LinkedScrollMode::EqualDistance => follower.view.y + (self.view.y - before) * ratio,
            LinkedScrollMode::MatchPagePosition => {
                let change = self.page_fraction(self.view.y)? - self.page_fraction(before)?;
                let position = follower.page_fraction(follower.view.y)? + change * f64::from(ratio);
                let page = (position.floor() as usize).min(follower.page_count() - 1);
                let (top, span) = follower.page_span(page)?;
                top + span * (position - page as f64) as f32 - follower.view.height / 2.
            }
        };
        let limit = (follower.layout.content.height - follower.view.height).max(0.);
        let dy = target.clamp(0., limit) - follower.view.y;
        (dy.is_finite() && dy != 0.).then_some(dy)
    }
}

impl PdfWindow {
    pub fn can_link_reference(&self) -> bool {
        self.viewer().is_some_and(PdfViewer::can_link)
            && self
                .split_viewer
                .as_deref()
                .is_some_and(PdfViewer::can_link)
    }

    // Snapshot only the three kinds of user input. A programmatic scroll
    // comes back through ViewChanged and must never start a second gesture.
    pub(super) fn reference_input(&self, message: &Message) -> Option<(Pane, f32)> {
        if !self.reading.linked.enabled || self.split_viewer.is_none() {
            return None;
        }
        let (source, input) = match message {
            Message::Viewer(m) => (self.reading.pane, m),
            Message::SplitViewer(m) => (self.reading.pane.other(), m),
            _ => return None,
        };
        match input {
            PdfMessage::UserViewChanged(_)
            | PdfMessage::ScrollBy { .. }
            | PdfMessage::Pan { .. } => Some((source, self.reference_pane(source)?.view.y)),
            _ => None,
        }
    }

    fn reference_pane(&self, pane: Pane) -> Option<&PdfViewer> {
        if pane == self.reading.pane {
            self.viewer()
        } else {
            self.split_viewer.as_deref()
        }
    }

    pub(super) fn follow_reference(&mut self, (source, y): (Pane, f32)) -> Task<Message> {
        if source != self.reading.pane
            && (self.is_typing()
                || self.blocks_title_bar_drag()
                || self
                    .viewer()
                    .is_some_and(|v| v.is_dragging_selection() || v.panning() || v.eraser_active()))
        {
            return Task::none();
        }
        let Some(dy) = self.reference_pane(source).and_then(|v| {
            v.linked_delta(
                y,
                self.reference_pane(source.other())?,
                source,
                self.reading.linked,
                self.reading.mode,
            )
        }) else {
            return Task::none();
        };
        let message = PdfMessage::ScrollBy { dx: 0., dy };
        if source == self.reading.pane {
            self.split_viewer_update(message)
        } else {
            self.viewer_update(message)
        }
    }
}
