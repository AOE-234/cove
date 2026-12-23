//! The room of the page beside the active one: which of the two comes first,
//! the share of the first, and that room with nothing in it. What such a page
//! may send says only how it is looked at.
use super::*;
use prev::image::canvas::CanvasEvent;

impl Message {
    /// This message if it only says how a page is looked at, or which one is.
    pub(in crate::app) fn view_only(self) -> Self {
        let passive = match &self {
            Self::Strip(..) | Self::Markdown(_, markdown::Message::Scrolled(_)) => true,
            Self::Pair(_, _, _, action) => {
                matches!(action, PaneAction::Peer(_) | PaneAction::Activate)
            }
            Self::Pdf(_, message) | Self::Image(_, image_window::Message::Markup(_, message)) => {
                passive_view(message)
            }
            Self::Image(_, image_window::Message::Canvas(event)) => matches!(
                event,
                CanvasEvent::ViewChanged { .. }
                    | CanvasEvent::Tick(_)
                    | CanvasEvent::ZoomBy { .. }
                    | CanvasEvent::Pan { .. }
            ),
            _ => false,
        };
        if passive { self } else { Self::Nothing }
    }
}

impl Window {
    pub(in crate::app) fn has_companion(&self, doc: DocId) -> bool {
        self.comparison_state.is_some_and(|state| match state {
            ComparisonState::Choosing(c) => c.ticket.owner == doc,
            ComparisonState::Paired(p) => p.docs.contains(&doc),
        })
    }

    fn companion_side(&self) -> Option<(bool, f32)> {
        Some(match self.comparison_state? {
            ComparisonState::Choosing(c) => (c.empty_first, c.ratio),
            ComparisonState::Paired(p) => (p.docs[0] != self.active_tab().id, p.ratio),
        })
    }

    pub(in crate::app) fn blank_companion(&self) -> Option<Companion<'_>> {
        let (first, ratio) = self
            .companion_side()
            .filter(|_| self.has_companion(self.active_tab().id))?;
        Some(Companion {
            link: None,
            body: space().into(),
            first,
            ratio,
            orientation: self.comparison_state?.orientation(),
            bounds: &self.companion_bounds,
            resize: Box::new(|_| ui::Outside::new(Message::Nothing)),
        })
    }

    pub(in crate::app) fn companion_length(&self) -> Option<f32> {
        let bounds = self.companion_bounds.get();
        let (first, ratio) = self.companion_side()?;
        let extent = match self.comparison_state?.orientation() {
            SplitOrientation::Vertical => bounds.width,
            SplitOrientation::Horizontal => bounds.height,
        };
        (extent > 1.).then_some(extent / if first { ratio } else { 1. - ratio })
    }
}
