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

    /// Whether a press at `at`, on the page drawn in `bounds`, can only
    /// begin selecting its text.
    pub fn starts_text_drag(&self, at: iced::Point, bounds: iced::Rectangle) -> bool {
        self.viewer().is_some_and(|viewer| {
            let at = at - bounds.position();
            viewer.starts_text_drag(at.x + viewer.view.x, at.y + viewer.view.y)
        })
    }

    /// Whether `event`, at `at` on the page drawn in `bounds`, opens a field.
    pub fn opens_field(&self, event: &Event, at: iced::Point, bounds: iced::Rectangle) -> bool {
        reading::split::left_press(event)
            && self.viewer().is_some_and(|viewer| {
                let at = at - bounds.position();
                viewer.opens_field(at.x + viewer.view.x, at.y + viewer.view.y)
            })
    }

    /// After a press brought this page into use, or went to the view beside
    /// it, no key acts on what was chosen here before.
    pub fn choose_nothing(&mut self) {
        self.pages_focus = false;
        if let Some(viewer) = self.viewer_mut() {
            viewer.edit.selected = None;
            viewer.edit.nothing_chosen = true;
        }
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
        let (beside, pointed) = (self.peer, self.pointed);
        let peer = Bound::new(self.peer.canvas_id.clone(), peer)
            .block_keyboard(true)
            .observe(move |event, cursor, bounds| {
                if pointed.text_drag_ends(event) {
                    return Some((focus.clone(), false));
                }
                let at = cursor.position_over(bounds)?;
                (!matches!(event, Event::Mouse(mouse::Event::ButtonPressed(button))
                        if reading::context_menu::secondary(*button, front.modifiers)
                        || reading::split::pan_press(*button, front.modifiers, front.step_tool().hand))
                    // Laser captures page presses above both canvases. Let
                    // the passive scroll bar take its own drag without focus.
                    && !front.laser_on_page()
                    && matches!(
                        event,
                        Event::Mouse(mouse::Event::ButtonPressed(_))
                            | Event::Touch(iced::touch::Event::FingerPressed { .. })
                    )
                    && !beside.opens_field(event, at, bounds)
                    && !pointed.text_drag_takes(event, || beside.starts_text_drag(at, bounds)))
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
