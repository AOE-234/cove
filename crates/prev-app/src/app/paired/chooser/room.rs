//! The room of the page beside the active one: which of the two comes first,
//! the share of the first, and that room with nothing in it. What such a page
//! may send says only how it is looked at.
use super::*;
use prev::image::canvas::CanvasEvent;

impl Message {
    /// This message if it only says how a page is looked at, or which one is.
    pub(in crate::app) fn view_only(self) -> Self {
        let passive = match &self {
            Self::Strip(..)
            | Self::Image(_, image_window::Message::Reading(ReadingControl::ZoomBlocked)) => true,
            Self::Markdown(_, message) => matches!(
                message,
                markdown::Message::Scrolled(_)
                    | markdown::Message::ZoomIn
                    | markdown::Message::ZoomOut
                    | markdown::Message::Reading(ReadingControl::ZoomBlocked)
            ),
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
            pointed: &self.pointed,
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

    pub(in crate::app) fn toolbar_hand(&self) -> bool {
        let Content::Document(d) = &self.active_tab().content else {
            return false;
        };
        d.pdf.as_ref().is_some_and(|pdf| pdf.step_tool().hand)
            || d.images.as_ref().is_some_and(|image| image.hand_active())
            || d.markdown.as_ref().is_some_and(|md| md.pan_mode())
    }

    /// PDF hits are in page coordinates. Other menus anchor at the window point.
    pub(super) fn peer_press(
        &self,
        d: &Document,
        event: &Event,
        keys: Modifiers,
        at: iced::Point,
    ) -> Option<PaneAction> {
        use iced::mouse::Event::ButtonPressed;
        match event {
            Event::Mouse(ButtonPressed(button)) if bar::context_menu::secondary(*button, keys) => {
                d.pdf.is_none().then(|| PaneAction::Context {
                    at,
                    image: d.images.as_ref().map(|i| i.picture_id()),
                })
            }
            Event::Mouse(ButtonPressed(button))
                if bar::split::pan_press(*button, keys, self.toolbar_hand()) =>
            {
                None
            }
            Event::Mouse(ButtonPressed(_))
            | Event::Touch(iced::touch::Event::FingerPressed { .. }) => Some(PaneAction::Activate),
            _ => None,
        }
    }
}

impl Prev {
    pub(in crate::app::paired) fn peer_context(
        &mut self,
        id: window::Id,
        other: DocId,
        at: iced::Point,
        image: Option<u64>,
    ) -> Task<Message> {
        let Some(Tab {
            content: Content::Document(d),
            ..
        }) = self.tab(other)
        else {
            return Task::none();
        };
        let menu = match image {
            Some(load)
                if d.images
                    .as_ref()
                    .is_some_and(|i| i.is_current_ready() && i.picture_id() == load) =>
            {
                Message::Image(other, image_window::Message::Context(Some(at)))
            }
            None if d.markdown.is_some() => {
                Message::Markdown(other, markdown::Message::Context(Some(at)))
            }
            _ => return Task::none(),
        };
        Task::batch([self.select(id, other), self.update_inner(menu)])
    }
}
