//! prev: a force click on a trackpad, for Look Up and link previews.
//!
//! Each macOS view owns its gesture. The stage transition is delivered as a
//! window event, using a reserved mouse button so iced can carry it to widgets.

/// Reserved for the start of a Force Click in the window receiving the event.
pub const BUTTON: u16 = u16::MAX;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Gesture {
    pressed: bool,
    forced: bool,
}

impl Gesture {
    pub(crate) fn press(&mut self) {
        *self = Self {
            pressed: true,
            forced: false,
        };
    }

    pub(crate) fn pressure(&mut self, stage: i64) -> bool {
        let force = self.pressed && !self.forced && stage >= 2;
        self.forced |= force;
        force
    }

    /// Ends the gesture and says whether its ordinary click must be suppressed.
    pub(crate) fn release(&mut self) -> bool {
        std::mem::take(self).forced
    }

    pub(crate) fn cancel(&mut self) {
        // Keep the suppression latch until mouseUp. Leaving and re-entering
        // during the same press must neither re-arm nor follow a link.
        self.pressed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_armed_in_a_never_dispatches_a_force_click_to_b() {
        let mut a = Gesture::default();
        let mut b = Gesture::default();
        a.press();
        assert!(!a.pressure(1));
        assert!(a.pressure(2));
        a.cancel();
        assert!(!b.pressure(2));
        assert!(!a.pressure(2));
        assert!(a.release());
        assert!(!b.release());
    }

    #[test]
    fn force_release_suppresses_the_ordinary_click_and_rearms_only_on_a_new_press() {
        assert_eq!(BUTTON, u16::MAX);
        let mut gesture = Gesture::default();
        gesture.press();
        assert!(gesture.pressure(2));
        assert!(!gesture.pressure(0));
        assert!(!gesture.pressure(2));
        assert!(gesture.release());
        assert!(!gesture.release());
        assert!(!gesture.pressure(2));
        gesture.press();
        assert!(!gesture.release());
    }
}
