//! What Windows' wheel messages mean. A mouse wheel turns in whole
//! notches of 120 units. A touchpad, and some mice, send many small parts of
//! one, and a pinch on a touchpad comes as a wheel with Ctrl held that no key
//! holds.

use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES, SystemParametersInfoW, WHEEL_DELTA,
};

use crate::dpi::PhysicalPosition;
use crate::event::MouseScrollDelta;
use crate::platform::wheel::WheelAcceleration;

/// How far a page moves for a notch at Windows' own setting of three
/// lines, in logical points: as far as in Edge.
const NOTCH: f64 = 100.0;
/// The points a line stands for (`iced_widget::scrollable::wheel_distance`).
const LINE: f64 = 60.0;
/// The part of that distance the acceleration counts: with this a steady
/// seven notches a second still counts as reading, and gets no help.
const FELT: f64 = 0.5;
/// Seconds after a small part of a notch in which whole notches are taken
/// for a touchpad's too, and Ctrl for no wish to zoom.
const FINE: f64 = 0.5;

#[derive(Debug, Default)]
pub(crate) struct Wheel {
    acceleration: WheelAcceleration,
    last_fine: Option<f64>,
    /// Parts of a notch turned with Ctrl held, until they make a whole one.
    owed: i32,
}

/// One wheel message.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Turn {
    /// In 120ths of a notch, up or right.
    pub units: i32,
    pub horizontal: bool,
    /// Whether the message says that Shift is held, or Ctrl.
    pub shift: bool,
    pub zooms: bool,
    /// Whether a Ctrl key really is down.
    pub control: bool,
    /// Seconds on Windows' own clock.
    pub time: f64,
    pub position: (f64, f64),
    /// The lines or letters a notch moves by, from Windows' settings.
    pub lines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Meaning {
    Scroll(MouseScrollDelta),
    /// Makes what is under the pointer this many times larger.
    Pinch(f64),
    Nothing,
}

/// The lines a notch moves by, or letters for a wheel that tilts.
pub(crate) fn lines(horizontal: bool) -> u32 {
    let mut lines = 3u32;
    let setting = if horizontal {
        SPI_GETWHEELSCROLLCHARS
    } else {
        SPI_GETWHEELSCROLLLINES
    };
    // A failed call leaves Windows' own default.
    unsafe { SystemParametersInfoW(setting, 0, (&raw mut lines).cast(), 0) };
    lines
}

impl Wheel {
    pub fn turned(&mut self, turn: Turn) -> Meaning {
        let whole = WHEEL_DELTA as i32;
        let notches = f64::from(turn.units) / f64::from(whole);
        if turn.zooms {
            self.acceleration = WheelAcceleration::default();
            if !turn.control {
                return Meaning::Pinch(notches.exp());
            }
            // A page that coasts on after the fingers lift does not begin to
            // zoom when Ctrl is pressed for something else.
            if self.scrolled_finely(turn.time) {
                self.last_fine = Some(turn.time);
                return Meaning::Nothing;
            }
            // A step of zoom for each notch, however finely it comes.
            if self.owed.signum() * turn.units.signum() < 0 {
                self.owed = 0;
            }
            self.owed += turn.units;
            let steps = self.owed / whole;
            self.owed %= whole;
            if steps == 0 {
                return Meaning::Nothing;
            }
            return Meaning::Scroll(MouseScrollDelta::LineDelta(0.0, steps as f32));
        }
        self.owed = 0;

        // A page at a time is Windows' setting for the largest number.
        let lines = if turn.lines == u32::MAX {
            24.0
        } else {
            f64::from(turn.lines)
        };
        let points = notches * NOTCH * lines / 3.0;
        let both = |along: f64| {
            if turn.horizontal {
                (along, 0.0)
            } else {
                (0.0, along)
            }
        };
        let fine = turn.units % whole != 0 || self.scrolled_finely(turn.time);
        if fine {
            self.last_fine = Some(turn.time);
            self.acceleration = WheelAcceleration::default();
            let (x, y) = both(points);
            let (x, y) = if turn.shift { (y, x) } else { (x, y) };
            return Meaning::Scroll(MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y)));
        }
        self.last_fine = None;

        let (x, y) = both(points * FELT);
        let felt = MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y));
        let gain = match self
            .acceleration
            .scroll(felt, turn.time, turn.position, 0, 0, false)
        {
            MouseScrollDelta::PixelDelta(sped) if points != 0.0 => {
                (sped.x + sped.y) / (points * FELT)
            }
            _ => 1.0,
        };
        let (x, y) = both(points * gain / LINE);
        Meaning::Scroll(MouseScrollDelta::LineDelta(x as f32, y as f32))
    }

    /// Whether a touchpad scrolled just before `time`.
    fn scrolled_finely(&self, time: f64) -> bool {
        self.last_fine
            .is_some_and(|last| (0.0..FINE).contains(&(time - last)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(units: i32, time: f64) -> Turn {
        Turn {
            units,
            horizontal: false,
            shift: false,
            zooms: false,
            control: false,
            time,
            position: (300.0, 300.0),
            lines: 3,
        }
    }

    fn points(meaning: Meaning) -> (f64, f64) {
        match meaning {
            Meaning::Scroll(MouseScrollDelta::LineDelta(x, y)) => {
                (f64::from(x) * LINE, f64::from(y) * LINE)
            }
            Meaning::Scroll(MouseScrollDelta::PixelDelta(p)) => (p.x, p.y),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_notch_moves_as_far_as_windows_settings_say() {
        let mut wheel = Wheel::default();
        assert!((points(wheel.turned(turn(-120, 1.0))).1 + 100.0).abs() < 1e-3);
        assert!(
            (points(wheel.turned(Turn {
                lines: 6,
                ..turn(120, 3.0)
            }))
            .1 - 200.0)
                .abs()
                < 1e-3
        );
        assert_eq!(
            points(wheel.turned(Turn {
                lines: 0,
                ..turn(120, 5.0)
            })),
            (0.0, 0.0)
        );
        let page = points(wheel.turned(Turn {
            lines: u32::MAX,
            ..turn(120, 7.0)
        }))
        .1;
        assert!((page - 800.0).abs() < 1e-3);
        let (x, y) = points(wheel.turned(Turn {
            horizontal: true,
            ..turn(120, 9.0)
        }));
        assert!((x - 100.0).abs() < 1e-3 && y == 0.0);
    }

    #[test]
    fn a_touchpad_moves_the_page_with_the_fingers() {
        let mut wheel = Wheel::default();
        for (step, units) in [-7, -31, -120, -240, -12].into_iter().enumerate() {
            let meant = wheel.turned(turn(units, 1.0 + step as f64 * 0.008));
            assert!(matches!(
                meant,
                Meaning::Scroll(MouseScrollDelta::PixelDelta(_))
            ));
            assert!((points(meant).1 - f64::from(units) / 1.2).abs() < 1e-9);
        }
        // A mouse wheel turned later is a mouse wheel again.
        let meant = wheel.turned(turn(-120, 3.0));
        assert!(matches!(
            meant,
            Meaning::Scroll(MouseScrollDelta::LineDelta(..))
        ));
        let shifted = Turn {
            shift: true,
            ..turn(-30, 9.0)
        };
        assert_eq!(points(wheel.turned(shifted)), (-25.0, 0.0));
    }

    #[test]
    fn reading_pace_is_never_sped_up_and_a_long_spin_is() {
        let mut wheel = Wheel::default();
        for step in 0..60 {
            let moved = points(wheel.turned(turn(-120, 1.0 + f64::from(step) / 6.0))).1;
            assert!((moved + 100.0).abs() < 1e-3, "{step}: {moved}");
        }
        let mut wheel = Wheel::default();
        let spun: Vec<f64> = (0..120)
            .map(|step| -points(wheel.turned(turn(-120, 1.0 + f64::from(step) * 0.04))).1)
            .collect();
        assert!(spun[..12].iter().all(|moved| (moved - 100.0).abs() < 1e-3));
        assert!(spun[119] > 600.0, "{}", spun[119]);
        assert!(spun.windows(2).all(|pair| pair[1] >= pair[0] - 1e-3));
    }

    #[test]
    fn ctrl_zooms_a_step_for_each_whole_notch_and_a_pinch_smoothly() {
        let mut wheel = Wheel::default();
        let held = Turn {
            zooms: true,
            control: true,
            ..turn(0, 1.0)
        };
        let step = |lines| Meaning::Scroll(MouseScrollDelta::LineDelta(0.0, lines));
        assert_eq!(wheel.turned(Turn { units: 120, ..held }), step(1.0));
        assert_eq!(
            wheel.turned(Turn {
                units: -240,
                ..held
            }),
            step(-2.0)
        );
        for _ in 0..3 {
            assert_eq!(wheel.turned(Turn { units: 30, ..held }), Meaning::Nothing);
        }
        assert_eq!(wheel.turned(Turn { units: 30, ..held }), step(1.0));
        let pinch = Turn {
            control: false,
            ..held
        };
        let Meaning::Pinch(out) = wheel.turned(Turn {
            units: -12,
            ..pinch
        }) else {
            panic!()
        };
        let Meaning::Pinch(into) = wheel.turned(Turn { units: 12, ..pinch }) else {
            panic!()
        };
        assert!(out < 1.0 && (out * into - 1.0).abs() < 1e-9 && (into - 1.105).abs() < 1e-3);
    }

    #[test]
    fn a_page_that_coasts_on_does_not_zoom_when_ctrl_is_pressed() {
        let mut wheel = Wheel::default();
        wheel.turned(turn(-90, 1.0));
        let with_ctrl = |time| Turn {
            zooms: true,
            control: true,
            ..turn(-120, time)
        };
        for step in 0..100 {
            let time = 1.1 + f64::from(step) * 0.01;
            assert_eq!(wheel.turned(with_ctrl(time)), Meaning::Nothing);
        }
        // A pinch is meant, however soon it comes.
        let pinch = Turn {
            control: false,
            ..with_ctrl(2.1)
        };
        assert!(matches!(wheel.turned(pinch), Meaning::Pinch(_)));
        assert!(matches!(wheel.turned(with_ctrl(2.7)), Meaning::Scroll(_)));
    }
}
