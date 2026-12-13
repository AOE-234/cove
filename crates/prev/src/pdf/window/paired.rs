//! The second *tab* in a comparison has its own viewer. No read-only
//! split viewer, document handle, editor or second set of toolbars is created.
use super::*;
use crate::ui::{Outside, bound::Bound, reading};
use iced::{Event, mouse};

impl PdfWindow {
    pub fn can_show_beside(&self) -> bool {
        !self.image_mode
            && !self.in_slideshow()
            && !self.split_view_active()
            && matches!(self.state, State::Opening(_) | State::Ready(_))
    }
}

#[derive(Clone, Debug)]
pub enum PaneAction {
    Activate,
    Link,
    Swap,
    Resize(Drag),
    Done,
    Peer(Box<Message>),
}

pub struct Comparison<'a> {
    pub orientation: prev_store::settings::SplitOrientation,
    pub peer: &'a PdfWindow,
    pub left_active: bool,
    pub ratio: f32,
    pub linked: bool,
    pub send: Box<dyn Fn(PaneAction) -> Outside + 'a>,
}

impl<'a> Comparison<'a> {
    pub(super) fn view(
        self,
        front: &'a PdfWindow,
        primary: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(viewer) = self.peer.viewer() else {
            return primary;
        };
        let event = |action| Message::Side((self.send)(action));
        let activate = event(PaneAction::Activate);
        let unlock_peer = event(PaneAction::Peer(Box::new(Message::Reading(
            reading::controls::Control::Unlock,
        ))));
        let done = event(PaneAction::Done);
        let resize: std::rc::Rc<dyn Fn(PaneAction) -> Outside + 'a> = self.send.into();
        let send = std::rc::Rc::clone(&resize);
        // A press on the inactive page only activates it. Otherwise a hidden
        // armed pen or eraser could mark the answer key on the first click.
        // Its wheel, pinch and redraw are always scoped to that document.
        let peer = self
            .peer
            .canvas_with_peer(viewer, None, Some(front), front.laser_on_page())
            .map(move |message| Message::Side(send(PaneAction::Peer(Box::new(message)))));
        let focus = activate.clone();
        let peer = Bound::new(self.peer.canvas_id.clone(), peer)
            .viewport_only()
            .observe(move |event, cursor, bounds| {
                (cursor.is_over(bounds)
                    // Laser captures page presses above both canvases. Let
                    // the passive scroll bar take its own drag without focus.
                    && !front.laser_on_page()
                    && matches!(
                        event,
                        Event::Mouse(mouse::Event::ButtonPressed(_))
                            | Event::Touch(iced::touch::Event::FingerPressed { .. })
                    ))
                .then(|| (focus.clone(), true))
            });
        // Each unlock control belongs to its own viewport. The close button
        // sits above the passive hit target, so it never selects or marks it.
        let primary = reading::split::primary(
            iced::widget::stack![primary, front.reading.badge(Message::Reading),].into(),
        );
        let name = self
            .peer
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let secondary = reading::split::secondary(
            iced::widget::stack![peer, self.peer.reading.badge(|_| unlock_peer),].into(),
            done,
            Some(name),
            Some(&front.split_badge_bounds),
        );
        let (left, right) = if self.left_active {
            (primary, secondary)
        } else {
            (secondary, primary)
        };
        reading::split::panes(left, right, self.orientation, self.ratio, move |drag| {
            Message::Side(resize(PaneAction::Resize(drag)))
        })
    }
}

impl PdfWindow {
    pub fn comparison_canvas(&self) -> Element<'_, Message> {
        self.viewer().map_or_else(
            || container(text("Opening…")).center(Fill).into(),
            |v| self.canvas_with_peer(v, None, None, false),
        )
    }
}
