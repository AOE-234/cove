//! The room of the page beside the active one: which of the two comes first,
//! the share of the first, and that room with nothing in it. What such a page
//! may send says only how it is looked at, and which of its text is selected.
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
                    | markdown::Message::TextSelected(_)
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
                CanvasEvent::ViewChanged { .. } | CanvasEvent::Tick(_) | CanvasEvent::ZoomBy { .. }
            ),
            _ => false,
        };
        if passive { self } else { Self::Nothing }
    }
}

impl Document {
    /// Whether a drag on this page selects its text, with no tool in hand.
    pub(in crate::app::paired) fn selects_text(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pdf| {
            let tool = pdf.step_tool();
            !tool.hand && tool.tool == prev::pdf::markup::Tool::Select
        }) || (self.markdown.as_ref()).is_some_and(|md| !md.is_editing() && !md.pan_mode())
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
        if self.comparing_pdfs() {
            return None;
        }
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

    /// What an event does over the page not in use, and whether that page
    /// is kept from seeing it. A press that can only select its text goes on
    /// to the page, which comes into use as the drag is let go. A PDF finds
    /// its own menu's place on the page, and other menus open at the pointer.
    pub(super) fn peer_event(
        &self,
        d: &Document,
        event: &Event,
        keys: Modifiers,
        cursor: iced::mouse::Cursor,
        bounds: iced::Rectangle,
    ) -> Option<(PaneAction, bool)> {
        if self.pointed.text_drag_ends(event) {
            return Some((PaneAction::Activate, false));
        }
        let at = cursor.position_over(bounds)?;
        let action = self.peer_press(d, event, keys, at)?;
        let activates = matches!(action, PaneAction::Activate);
        if activates && (d.pdf.as_ref()).is_some_and(|pdf| pdf.opens_field(event, at, bounds)) {
            return None;
        }
        let selects = activates
            && self.pointed.text_drag_takes(event, || {
                let pdf = d.pdf.as_deref();
                d.selects_text() && pdf.is_none_or(|pdf| pdf.starts_text_drag(at, bounds))
            });
        (!selects).then_some((action, true))
    }

    fn peer_press(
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
    /// The canvas not in use may change its view, select its text and peek at
    /// a link, never follow one or edit. Its page comes into use just before
    /// the end of a text drag arrives, so that end counts either way, and
    /// before a press that opens a field, so that the next key goes there.
    pub(in crate::app::paired) fn peer_message(
        &mut self,
        id: window::Id,
        active: DocId,
        other: DocId,
        message: pdf_window::Message,
    ) -> Task<Message> {
        use pdf_window::Message::{ContextMenu, Viewer};
        let in_use = self.active(id) == Some(active);
        let busy = self.window_busy(id) || self.quit_in_progress();
        let viewer = (self.tab(other).and_then(Tab::reading_pdf)).and_then(PdfWindow::viewer);
        let mut activate = Task::none();
        let message = match message {
            Viewer(
                PdfMessage::Drag { .. } | PdfMessage::Release { .. } | PdfMessage::CancelPress,
            ) if viewer.is_some_and(|v| v.is_dragging_selection()) => message,
            ContextMenu { .. } if in_use && !busy => {
                let activate = self.use_page(id, other);
                return Task::batch([activate, self.on_pdf_context(other, message)]);
            }
            Viewer(PdfMessage::Press { x, y, clicks, .. })
                if in_use
                    && !busy
                    && viewer.is_some_and(|v| v.starts_text_drag(x, y) || v.opens_field(x, y)) =>
            {
                if viewer.is_some_and(|v| v.opens_field(x, y)) {
                    activate = self.use_page(id, other);
                }
                Viewer(PdfMessage::Press {
                    x,
                    y,
                    clicks,
                    link: None,
                })
            }
            Viewer(PdfMessage::Peek { .. }) if in_use && !busy => message,
            _ if in_use && passive_view(&message) => message,
            _ => return Task::none(),
        };
        Task::batch([activate, self.update_inner(Message::Pdf(other, message))])
    }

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

impl Window {
    /// Both panes hold an open PDF, drawn as one canvas.
    pub(in crate::app::paired) fn comparing_pdfs(&self) -> bool {
        self.pair().is_some_and(|pair| {
            let mut docs = pair.docs.iter();
            docs.all(|&doc| self.live_pair_candidate(doc).is_some())
        })
    }
}
