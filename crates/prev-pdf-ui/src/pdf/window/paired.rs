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
    Context { at: iced::Point, image: Option<u64> },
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
    pub pointed: &'a reading::split::Pointed,
    pub send: Box<dyn Fn(PaneAction) -> Outside + 'a>,
}

impl<'a> Comparison<'a> {
    pub(super) fn view(
        self,
        front: &'a PdfWindow,
        primary: Element<'a, Message>,
        panels: u8,
    ) -> Element<'a, Message> {
        let Some(viewer) = self.peer.viewer() else {
            return primary;
        };
        let event = |action| Message::Side((self.send)(action));
        let activate = event(PaneAction::Activate);
        let resize: std::rc::Rc<dyn Fn(PaneAction) -> Outside + 'a> = self.send.into();
        let send = std::rc::Rc::clone(&resize);
        // Let the canvas locate a context click in its own scrolled page.
        // Capture ordinary presses before an armed pen can mark the answer key.
        let peer = self
            .peer
            .canvas_beside(viewer, None, front.laser_on_page(), panels)
            .map(move |message| Message::Side(send(PaneAction::Peer(Box::new(message)))));
        let focus = activate.clone();
        let peer = Bound::new(self.peer.canvas_id.clone(), peer)
            .viewport_only()
            .observe(move |event, cursor, bounds| {
                (cursor.is_over(bounds)
                    && !matches!(event, Event::Mouse(mouse::Event::ButtonPressed(button))
                        if reading::context_menu::secondary(*button, front.modifiers)
                        || reading::split::pan_press(*button, front.modifiers, front.step_tool().hand))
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
        let primary = reading::split::primary(primary, panels);
        let secondary = peer.into();
        let (left, right) = if self.left_active {
            (primary, secondary)
        } else {
            (secondary, primary)
        };
        reading::split::panes(
            [left, right],
            self.orientation,
            self.ratio,
            panels,
            None,
            self.pointed,
            move |drag| Message::Side(resize(PaneAction::Resize(drag))),
        )
    }
}

impl PdfWindow {
    pub fn comparison_canvas(&self) -> Element<'_, Message> {
        self.viewer().map_or_else(
            || container(text("Opening…")).center(Fill).into(),
            |v| self.canvas_beside(v, None, false, 0),
        )
    }
}
