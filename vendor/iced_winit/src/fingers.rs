//! Fingers and pens on the screen, as the mouse they stand for: nothing else
//! in Cove hears of either. A pen is a mouse whose button is its tip. A tap
//! of a finger is a click, and one that stays is the right button. A finger
//! that moves scrolls, and the page glides on once it lifts; where the
//! pointer would say that the mouse drags something, it drags that. Two
//! fingers zoom and move the page.

use crate::core::keyboard::Modifiers;
use crate::core::mouse::{Button, Interaction};
use crate::core::time::{Duration, Instant};

use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, Touch, TouchPhase, WindowEvent};

type At = PhysicalPosition<f64>;

/// How far a finger may stray, in points, and still stay in one place.
const STRAY: f64 = 10.0;
/// How long a finger stays for the right button, as elsewhere in Windows.
const HOLD: Duration = Duration::from_millis(500);
/// A second tap this soon after another, and this near it in points, is where
/// that one was, for a double click.
const AGAIN: Duration = Duration::from_millis(400);
const NEAR: f64 = 16.0;
/// What the finger did in this time before it lifted is how fast it went.
const PACE: Duration = Duration::from_millis(100);
/// Seconds in which a gliding page loses most of its speed.
const EASE: f64 = 0.325;
/// Points a second below which a page stands.
const STILL: f64 = 40.0;
/// Points of scrolling with Ctrl held that make a page 1.1 times larger, as
/// for a pinch on a touchpad.
const ZOOM: f64 = 3.0;

/// The fingers on one window.
#[derive(Debug, Default)]
pub struct Fingers {
    /// Those that are down, the first put down first.
    down: Vec<(u64, At)>,
    doing: Doing,
    /// Whether the widgets have heard of all that was passed on.
    heard: bool,
    /// What came after a finger was put down, until they know of it and the
    /// pointer is the one they want there.
    later: Vec<Touch>,
    tapped: Option<(Instant, At)>,
}

#[derive(Debug, Default)]
enum Doing {
    #[default]
    Nothing,
    /// A finger is down that has not moved.
    Waiting { since: Instant, at: At },
    /// The mouse's button is down, held by a finger or by a pen's tip.
    Holding { button: Button, pen: bool },
    /// A tap has pressed the button, which comes up at the next drawing.
    Clicked { button: Button, stays: bool },
    /// How far the page has followed, and where the finger was lately.
    Scrolling { to: At, trail: Vec<(Instant, At)> },
    /// Points a second.
    Gliding { speed: (f64, f64), since: Instant },
    /// How far apart and where the fingers were when the page last followed.
    Zooming { apart: f64, middle: At },
}

/// Whether the mouse drags something where it has this pointer.
fn drags(over: Interaction) -> bool {
    matches!(
        over,
        Interaction::AllScroll
            | Interaction::Cell
            | Interaction::Crosshair
            | Interaction::Grab
            | Interaction::Grabbing
            | Interaction::Hidden
            | Interaction::Move
            | Interaction::ResizingHorizontally
            | Interaction::ResizingVertically
            | Interaction::ResizingDiagonallyUp
            | Interaction::ResizingDiagonallyDown
            | Interaction::ResizingColumn
            | Interaction::ResizingRow
    )
}

fn apart(a: At, b: At) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn press(button: Button, pressed: bool) -> WindowEvent {
    WindowEvent::MouseInput { pressed, button }
}

fn scroll(x: f64, y: f64) -> WindowEvent {
    WindowEvent::MouseWheel(MouseScrollDelta::PixelDelta(At::new(x, y)))
}

impl Fingers {
    /// What the mouse would do where a finger or a pen does `touch`. The
    /// pointer in the window is `over`, `held` are the keys held with it, and
    /// a point has `scale` pixels.
    pub fn touched(
        &mut self,
        touch: Touch,
        over: Interaction,
        held: Modifiers,
        scale: f64,
    ) -> Vec<WindowEvent> {
        if !self.heard && matches!(self.doing, Doing::Waiting { .. }) {
            self.later.push(touch);
            return Vec::new();
        }
        let now = touch.at;
        let mut does = Vec::new();
        if touch.phase != TouchPhase::Moved {
            does = self.catch_up(held, scale);
        }
        if let Some(button) = touch.pen {
            self.wrote(touch, button, &mut does);
        } else if touch.phase == TouchPhase::Started {
            // The hand that writes rests on the screen.
            if !matches!(self.doing, Doing::Holding { pen: true, .. }) {
                self.down.push((touch.id, touch.location));
                self.put_down(scale, now, &mut does);
            }
        } else if let Some(index) = self.down.iter().position(|(id, _)| *id == touch.id) {
            self.down[index].1 = touch.location;
            if touch.phase == TouchPhase::Moved {
                self.moved(index, over, scale, now, &mut does);
            } else {
                let _ = self.down.remove(index);
                let lifted = touch.phase == TouchPhase::Ended;
                self.lifted(touch.location, lifted, over, scale, now, &mut does);
            }
        }
        if !does.is_empty() {
            self.heard = false;
        }
        does
    }

    fn wrote(&mut self, touch: Touch, button: Button, does: &mut Vec<WindowEvent>) {
        match touch.phase {
            TouchPhase::Started => {
                self.end(does);
                self.down.clear();
                does.extend([
                    WindowEvent::CursorMoved(touch.location),
                    press(button, true),
                ]);
                self.doing = Doing::Holding { button, pen: true };
            }
            TouchPhase::Moved => does.push(WindowEvent::CursorMoved(touch.location)),
            TouchPhase::Ended => {
                does.push(WindowEvent::CursorMoved(touch.location));
                if let Doing::Holding { button, pen: true } = self.doing {
                    does.push(press(button, false));
                    self.doing = Doing::Nothing;
                }
            }
            TouchPhase::Cancelled => {
                if let Doing::Holding { button, pen: true } = self.doing {
                    does.push(press(button, false));
                    self.doing = Doing::Nothing;
                }
                does.push(WindowEvent::CursorLeft);
            }
        }
    }

    fn put_down(&mut self, scale: f64, now: Instant, does: &mut Vec<WindowEvent>) {
        self.end(does);
        match self.down[..] {
            [(_, at)] => {
                let at = match self.tapped {
                    Some((when, tapped))
                        if now.saturating_duration_since(when) < AGAIN
                            && apart(tapped, at) < NEAR * scale =>
                    {
                        tapped
                    }
                    _ => at,
                };
                does.push(WindowEvent::CursorMoved(at));
                self.doing = Doing::Waiting { since: now, at };
            }
            _ => self.begin_zoom(does),
        }
    }

    fn begin_zoom(&mut self, does: &mut Vec<WindowEvent>) {
        let (apart, middle) = self.pair();
        does.push(WindowEvent::CursorMoved(middle));
        self.doing = Doing::Zooming { apart, middle };
    }

    /// How far apart the first two fingers are, and the middle between them.
    fn pair(&self) -> (f64, At) {
        let (a, b) = (self.down[0].1, self.down[1].1);
        let middle = At::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
        (apart(a, b).max(1.0), middle)
    }

    fn moved(
        &mut self,
        index: usize,
        over: Interaction,
        scale: f64,
        now: Instant,
        does: &mut Vec<WindowEvent>,
    ) {
        let location = self.down[index].1;
        match &mut self.doing {
            Doing::Waiting { at, .. } if apart(*at, location) > STRAY * scale => {
                if drags(over) {
                    does.extend([
                        press(Button::Left, true),
                        WindowEvent::CursorMoved(location),
                    ]);
                    self.doing = Doing::Holding {
                        button: Button::Left,
                        pen: false,
                    };
                } else {
                    self.doing = Doing::Scrolling {
                        to: location,
                        trail: vec![(now, location)],
                    };
                }
            }
            Doing::Holding { pen: false, .. } => does.push(WindowEvent::CursorMoved(location)),
            Doing::Scrolling { trail, .. } => {
                trail.push((now, location));
                // One older than that stays, to measure from.
                while trail.len() > 2 && now.saturating_duration_since(trail[1].0) > PACE {
                    let _ = trail.remove(0);
                }
            }
            _ => {}
        }
    }

    /// Whether the page is behind the fingers. They tell of themselves many
    /// times for each picture of the screen, and the page follows once.
    fn behind(&self) -> bool {
        match self.doing {
            Doing::Scrolling { to, .. } => self.down.first().is_some_and(|(_, at)| *at != to),
            Doing::Zooming { apart, middle } => self.pair() != (apart, middle),
            _ => false,
        }
    }

    /// Has the page follow the fingers to where they are, just before it is
    /// drawn. `held` and `scale` are as for [`Self::touched`].
    pub fn catch_up(&mut self, held: Modifiers, scale: f64) -> Vec<WindowEvent> {
        if !self.behind() {
            return Vec::new();
        }
        self.heard = false;
        let by = |to: At, from: At| scroll((to.x - from.x) / scale, (to.y - from.y) / scale);
        match &mut self.doing {
            Doing::Scrolling { to, .. } => {
                let from = std::mem::replace(to, self.down[0].1);
                vec![by(*to, from)]
            }
            Doing::Zooming { apart, middle } => {
                let (was, from) = (*apart, *middle);
                let (apart, middle) = self.pair();
                self.doing = Doing::Zooming { apart, middle };
                let mut does = vec![WindowEvent::CursorMoved(middle), by(middle, from)];
                if apart != was && winit::platform::pinch::zooms() {
                    let points = ZOOM * (apart / was).ln() / 1.1f64.ln();
                    does.extend([
                        WindowEvent::ModifiersChanged(Modifiers::CTRL),
                        scroll(0.0, points),
                        WindowEvent::ModifiersChanged(held),
                    ]);
                }
                does
            }
            _ => Vec::new(),
        }
    }

    /// `lifted` is not so when Windows took the finger away, as for a pen.
    fn lifted(
        &mut self,
        location: At,
        lifted: bool,
        over: Interaction,
        scale: f64,
        now: Instant,
        does: &mut Vec<WindowEvent>,
    ) {
        match self.down[..] {
            [] => {}
            [(_, at)] => {
                if matches!(self.doing, Doing::Zooming { .. }) {
                    self.doing = Doing::Scrolling {
                        to: at,
                        trail: vec![(now, at)],
                    };
                }
                return;
            }
            _ => return self.begin_zoom(does),
        }
        match &self.doing {
            Doing::Waiting { since, at } if lifted && apart(*at, location) <= STRAY * scale => {
                let button = if now.saturating_duration_since(*since) < HOLD {
                    self.tapped = Some((now, *at));
                    Button::Left
                } else {
                    Button::Right
                };
                does.push(press(button, true));
                // The pointer stays, which brings up a bar that hides, but
                // not on a control, which would go on naming itself.
                let stays = button == Button::Left && over != Interaction::Pointer;
                self.doing = Doing::Clicked { button, stays };
            }
            Doing::Holding { pen: false, .. } => {
                // One that was taken away comes without its place.
                if lifted {
                    does.push(WindowEvent::CursorMoved(location));
                }
                self.end(does);
            }
            Doing::Scrolling { trail, .. } if lifted && prev_windows::pointer::glides() => {
                let (when, from) = trail
                    .iter()
                    .copied()
                    .find(|(when, _)| now.saturating_duration_since(*when) <= PACE)
                    .unwrap_or((now, location));
                let seconds = now.saturating_duration_since(when).as_secs_f64();
                let speed = |from: f64, to: f64| (to - from) / scale / seconds;
                let speed = (speed(from.x, location.x), speed(from.y, location.y));
                // Two places a moment apart say nothing of how fast it went.
                if seconds >= 0.01 && speed.0.hypot(speed.1) > STILL {
                    self.doing = Doing::Gliding { speed, since: now };
                } else {
                    self.end(does);
                }
            }
            _ => self.end(does),
        }
    }

    /// Ends what was being done, as if all fingers were lifted.
    fn end(&mut self, does: &mut Vec<WindowEvent>) {
        let stays = match std::mem::take(&mut self.doing) {
            Doing::Nothing => return,
            Doing::Clicked { button, stays } => {
                does.push(press(button, false));
                stays
            }
            Doing::Holding { button, .. } => {
                does.push(press(button, false));
                false
            }
            _ => false,
        };
        if !stays {
            does.push(WindowEvent::CursorLeft);
        }
    }

    /// The widgets have heard of all that was passed on. What was put off
    /// until then is to be done now, in its order.
    pub fn were_heard(&mut self) -> Vec<Touch> {
        self.heard = true;
        std::mem::take(&mut self.later)
    }

    /// The mouse moved, which ends the page's glide.
    pub fn give_way(&mut self) {
        if matches!(self.doing, Doing::Gliding { .. }) {
            self.doing = Doing::Nothing;
        }
    }

    /// Whether the window is to be drawn: the page is behind, or something
    /// goes on by itself, a step at each drawing.
    pub fn goes_on(&self) -> bool {
        self.behind() || matches!(self.doing, Doing::Clicked { .. } | Doing::Gliding { .. })
    }

    /// The next step of what goes on by itself, as the window is drawn.
    pub fn go_on(&mut self, now: Instant) -> Vec<WindowEvent> {
        let mut does = Vec::new();
        match &mut self.doing {
            // What was pressed is let go of only after it knows of it.
            Doing::Clicked { .. } if self.heard => self.end(&mut does),
            Doing::Gliding { speed, since } => {
                let left = (-now.saturating_duration_since(*since).as_secs_f64() / EASE).exp();
                let far = EASE * (1.0 - left);
                does.push(scroll(speed.0 * far, speed.1 * far));
                *speed = (speed.0 * left, speed.1 * left);
                *since = now;
                if speed.0.hypot(speed.1) < STILL {
                    self.end(&mut does);
                }
            }
            _ => {}
        }
        if !does.is_empty() {
            self.heard = false;
        }
        does
    }

    /// Whether the mouse's main button is down for a finger or a pen.
    pub fn hold(&self) -> bool {
        matches!(
            self.doing,
            Doing::Clicked {
                button: Button::Left,
                ..
            } | Doing::Holding {
                button: Button::Left,
                ..
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of two pixels a point, and a clock.
    struct Screen {
        fingers: Fingers,
        over: Interaction,
        now: Instant,
    }

    impl Screen {
        fn new(over: Interaction) -> Self {
            Self {
                fingers: Fingers::default(),
                over,
                now: Instant::now(),
            }
        }

        fn wait(&mut self, milliseconds: u64) {
            self.now += Duration::from_millis(milliseconds);
        }

        /// Something at a place in points. The widgets hear of it at once.
        fn does(&mut self, touch: Touch) -> Vec<WindowEvent> {
            let mut does = self
                .fingers
                .touched(touch, self.over, Modifiers::SHIFT, 2.0);
            does.extend(self.fingers.catch_up(Modifiers::SHIFT, 2.0));
            assert_eq!(self.fingers.were_heard(), []);
            does
        }

        fn finger(&mut self, id: u64, phase: TouchPhase, x: f64, y: f64) -> Vec<WindowEvent> {
            self.does(Touch {
                id,
                phase,
                location: At::new(x * 2.0, y * 2.0),
                at: self.now,
                pen: None,
            })
        }

        fn pen(&mut self, phase: TouchPhase, x: f64, button: Button) -> Vec<WindowEvent> {
            self.does(Touch {
                id: 9,
                phase,
                location: At::new(x * 2.0, 0.0),
                at: self.now,
                pen: Some(button),
            })
        }

        /// All that goes on by itself, drawn 60 times a second.
        fn rest(&mut self) -> Vec<WindowEvent> {
            let mut does = Vec::new();
            while self.fingers.goes_on() {
                self.wait(16);
                does.extend(self.fingers.go_on(self.now));
                assert_eq!(self.fingers.were_heard(), []);
            }
            does
        }

        /// A finger that moves down `y` points a step, from 100.
        fn swipe(&mut self, y: f64, steps: u32, each: u64) -> Vec<WindowEvent> {
            let mut does = self.finger(1, TouchPhase::Started, 50.0, 100.0);
            for step in 1..=steps {
                self.wait(each);
                let at = f64::from(step).mul_add(y, 100.0);
                does.extend(self.finger(1, TouchPhase::Moved, 50.0, at));
            }
            does
        }
    }

    fn at(x: f64, y: f64) -> WindowEvent {
        WindowEvent::CursorMoved(At::new(x * 2.0, y * 2.0))
    }

    /// How far all of it scrolls, in points.
    fn scrolled(does: &[WindowEvent]) -> f64 {
        does.iter()
            .map(|event| match event {
                WindowEvent::MouseWheel(MouseScrollDelta::PixelDelta(by)) => by.y,
                _ => 0.0,
            })
            .sum()
    }

    use Button::{Left, Right};
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    use WindowEvent::CursorLeft;

    #[test]
    fn a_tap_is_a_click_that_comes_up_at_the_next_drawing() {
        let mut screen = Screen::new(Interaction::Pointer);
        assert_eq!(screen.finger(1, Started, 10.0, 20.0), [at(10.0, 20.0)]);
        screen.wait(80);
        // A finger is never quite still.
        assert_eq!(screen.finger(1, Moved, 12.0, 21.0), []);
        assert_eq!(screen.finger(1, Ended, 12.0, 21.0), [press(Left, true)]);
        assert!(screen.fingers.hold());
        assert_eq!(screen.rest(), [press(Left, false), CursorLeft]);
        assert!(!screen.fingers.hold());
    }

    #[test]
    fn a_click_waits_until_its_press_was_heard() {
        let mut screen = Screen::new(Interaction::Pointer);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        let _ = screen.finger(1, Ended, 10.0, 20.0);
        screen.fingers.heard = false;
        assert_eq!(screen.fingers.go_on(screen.now), []);
        assert_eq!(screen.rest(), [press(Left, false), CursorLeft]);
    }

    #[test]
    fn a_tap_on_the_page_leaves_the_pointer_there() {
        let mut screen = Screen::new(Interaction::Text);
        let _ = screen.finger(1, Started, 10.0, 2.0);
        let _ = screen.finger(1, Ended, 10.0, 2.0);
        assert_eq!(screen.rest(), [press(Left, false)]);
    }

    #[test]
    fn a_second_tap_close_by_is_a_double_click() {
        let mut screen = Screen::new(Interaction::Text);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        let _ = screen.finger(1, Ended, 10.0, 20.0);
        screen.wait(150);
        assert_eq!(
            screen.finger(2, Started, 20.0, 26.0),
            [press(Left, false), at(10.0, 20.0)]
        );
        let _ = screen.finger(2, Ended, 20.0, 26.0);
        let _ = screen.rest();
        screen.wait(1000);
        assert_eq!(screen.finger(3, Started, 20.0, 26.0), [at(20.0, 26.0)]);
    }

    #[test]
    fn a_finger_that_stays_is_the_right_button() {
        let mut screen = Screen::new(Interaction::Pointer);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        screen.wait(600);
        assert_eq!(screen.finger(1, Ended, 11.0, 20.0), [press(Right, true)]);
        assert_eq!(screen.rest(), [press(Right, false), CursorLeft]);
    }

    #[test]
    fn a_finger_that_moves_scrolls_under_where_it_began() {
        let mut screen = Screen::new(Interaction::Pointer);
        let does = screen.swipe(-10.0, 10, 8);
        assert_eq!(does[0], at(50.0, 100.0));
        // The page begins to move where the finger has strayed too far.
        assert_eq!(scrolled(&does), -80.0);
        assert!(!does.contains(&press(Left, true)));
        assert_eq!(
            does.iter()
                .filter(|event| **event == at(50.0, 100.0))
                .count(),
            1
        );
    }

    #[test]
    fn a_page_follows_once_for_each_picture_and_misses_nothing() {
        winit::platform::pinch::set_zooms(true);
        let mut fingers = Fingers::default();
        let mut now = Instant::now();
        let mut touched = |fingers: &mut Fingers, id, phase, x: f64| {
            now += Duration::from_millis(2);
            let touch = Touch {
                id,
                phase,
                location: At::new(x, 0.0),
                at: now,
                pen: None,
            };
            let does = fingers.touched(touch, Interaction::None, Modifiers::empty(), 1.0);
            assert_eq!(fingers.were_heard(), []);
            does
        };
        let _ = touched(&mut fingers, 1, Started, 0.0);
        let _ = touched(&mut fingers, 1, Moved, 20.0);
        for x in 21..60 {
            assert_eq!(touched(&mut fingers, 1, Moved, f64::from(x)), []);
        }
        assert!(fingers.goes_on());
        assert_eq!(
            fingers.catch_up(Modifiers::empty(), 1.0),
            [scroll(39.0, 0.0)]
        );
        assert!(!fingers.goes_on());
        assert_eq!(fingers.catch_up(Modifiers::empty(), 1.0), []);
        // What is still owed comes before anything else does.
        let _ = touched(&mut fingers, 1, Moved, 70.0);
        assert_eq!(
            touched(&mut fingers, 2, Started, 170.0),
            [
                scroll(11.0, 0.0),
                CursorLeft,
                WindowEvent::CursorMoved(At::new(120.0, 0.0))
            ]
        );
        for x in 171..=280 {
            assert_eq!(touched(&mut fingers, 2, Moved, f64::from(x)), []);
        }
        let does = fingers.catch_up(Modifiers::empty(), 1.0);
        let WindowEvent::MouseWheel(MouseScrollDelta::PixelDelta(by)) = does[3] else {
            panic!("{does:?}");
        };
        // 2.1 times as far apart: 1.1 for each 3 points.
        assert!((1.1f64.powf(by.y / 3.0) - 2.1).abs() < 1e-9);
        assert!(!fingers.goes_on());
        winit::platform::pinch::set_zooms(false);
    }

    #[test]
    fn a_page_glides_on_slower_and_slower_and_stops_for_a_finger() {
        let mut screen = Screen::new(Interaction::None);
        let _ = screen.swipe(-10.0, 20, 8);
        assert_eq!(screen.finger(1, Ended, 50.0, -100.0), []);
        assert!(screen.fingers.goes_on());
        let steps = screen.rest();
        // 1250 points a second, for about a third of a second.
        let far = scrolled(&steps);
        assert!((-410.0..-370.0).contains(&far), "{far}");
        assert_eq!(steps.last(), Some(&CursorLeft));
        assert!(scrolled(&steps[..1]) < scrolled(&steps[5..6]));

        let _ = screen.swipe(-10.0, 20, 8);
        let _ = screen.finger(1, Ended, 50.0, -100.0);
        assert_eq!(
            screen.finger(2, Started, 50.0, 50.0),
            [CursorLeft, at(50.0, 50.0)]
        );
        assert!(!screen.fingers.goes_on());
    }

    #[test]
    fn a_finger_that_rests_before_it_lifts_leaves_the_page_where_it_is() {
        let mut screen = Screen::new(Interaction::None);
        let _ = screen.swipe(-10.0, 20, 8);
        screen.wait(300);
        assert_eq!(screen.finger(1, Ended, 50.0, -100.0), [CursorLeft]);
        assert!(!screen.fingers.goes_on());
    }

    #[test]
    fn the_mouse_ends_a_glide_without_losing_its_place() {
        let mut screen = Screen::new(Interaction::None);
        let _ = screen.swipe(-10.0, 20, 8);
        let _ = screen.finger(1, Ended, 50.0, -100.0);
        screen.fingers.give_way();
        assert_eq!(screen.rest(), []);
    }

    #[test]
    fn a_finger_drags_what_the_mouse_would_drag() {
        let mut screen = Screen::new(Interaction::Crosshair);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        assert_eq!(
            screen.finger(1, Moved, 30.0, 20.0),
            [press(Left, true), at(30.0, 20.0)]
        );
        assert!(screen.fingers.hold());
        assert_eq!(screen.finger(1, Moved, 40.0, 20.0), [at(40.0, 20.0)]);
        assert_eq!(
            screen.finger(1, Ended, 41.0, 20.0),
            [at(41.0, 20.0), press(Left, false), CursorLeft]
        );
        assert!(!screen.fingers.hold());
    }

    #[test]
    fn what_a_finger_does_waits_for_the_pointer_the_widgets_want() {
        let mut screen = Screen::new(Interaction::None);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        screen.fingers.heard = false;
        let touch = Touch {
            id: 1,
            phase: Moved,
            location: At::new(100.0, 40.0),
            at: screen.now,
            pen: None,
        };
        let over = Interaction::None;
        assert_eq!(
            screen.fingers.touched(touch, over, Modifiers::empty(), 2.0),
            []
        );
        screen.over = Interaction::Crosshair;
        assert_eq!(screen.fingers.were_heard(), [touch]);
        assert_eq!(screen.does(touch), [press(Left, true), at(50.0, 20.0)]);
    }

    #[test]
    fn a_flick_that_ends_before_the_widgets_know_of_it_moves_the_page_all_the_same() {
        let mut screen = Screen::new(Interaction::None);
        let _ = screen.finger(1, Started, 50.0, 100.0);
        screen.fingers.heard = false;
        for step in 1..=20 {
            screen.wait(8);
            let touch = Touch {
                id: 1,
                phase: if step < 20 { Moved } else { Ended },
                location: At::new(100.0, f64::from(step).mul_add(-20.0, 200.0)),
                at: screen.now,
                pen: None,
            };
            let does = screen
                .fingers
                .touched(touch, screen.over, Modifiers::empty(), 2.0);
            assert_eq!(does, []);
        }
        let put_off = screen.fingers.were_heard();
        let does: Vec<_> = put_off
            .into_iter()
            .flat_map(|touch| screen.does(touch))
            .collect();
        assert_eq!(scrolled(&does), -170.0);
        assert!((-410.0..-370.0).contains(&scrolled(&screen.rest())));
    }

    #[test]
    fn two_fingers_zoom_about_their_middle_and_take_the_page_along() {
        winit::platform::pinch::set_zooms(true);
        let mut screen = Screen::new(Interaction::Text);
        let _ = screen.finger(1, Started, 100.0, 100.0);
        assert_eq!(
            screen.finger(2, Started, 200.0, 100.0),
            [CursorLeft, at(150.0, 100.0)]
        );
        let does = screen.finger(2, Moved, 210.0, 100.0);
        assert_eq!(
            does,
            [
                at(155.0, 100.0),
                scroll(5.0, 0.0),
                WindowEvent::ModifiersChanged(Modifiers::CTRL),
                scroll(0.0, 3.0),
                WindowEvent::ModifiersChanged(Modifiers::SHIFT),
            ]
        );
        // The finger that is left scrolls on.
        assert_eq!(screen.finger(2, Ended, 210.0, 100.0), []);
        assert_eq!(screen.finger(1, Moved, 100.0, 90.0), [scroll(0.0, -10.0)]);

        winit::platform::pinch::set_zooms(false);
        let _ = screen.finger(3, Started, 200.0, 90.0);
        let does = screen.finger(3, Moved, 220.0, 90.0);
        assert_eq!(does, [at(160.0, 90.0), scroll(10.0, 0.0)]);
    }

    #[test]
    fn a_second_finger_lets_go_of_what_the_first_drags() {
        let mut screen = Screen::new(Interaction::Crosshair);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        let _ = screen.finger(1, Moved, 30.0, 20.0);
        assert_eq!(
            screen.finger(2, Started, 50.0, 20.0),
            [press(Left, false), CursorLeft, at(40.0, 20.0)]
        );
    }

    #[test]
    fn a_drag_windows_takes_away_ends_where_the_finger_last_was() {
        let mut screen = Screen::new(Interaction::Crosshair);
        let _ = screen.finger(1, Started, 50.0, 100.0);
        let _ = screen.finger(1, Moved, 80.0, 130.0);
        assert!(screen.fingers.hold());
        assert_eq!(
            screen.finger(1, Cancelled, 0.0, 0.0),
            [press(Left, false), CursorLeft]
        );
    }

    #[test]
    fn a_finger_windows_takes_away_presses_nothing() {
        let mut screen = Screen::new(Interaction::Pointer);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        assert_eq!(screen.finger(1, Cancelled, 10.0, 20.0), [CursorLeft]);
        let _ = screen.swipe(-10.0, 20, 8);
        assert_eq!(screen.finger(1, Cancelled, 50.0, -100.0), [CursorLeft]);
        assert!(!screen.fingers.goes_on());
    }

    #[test]
    fn a_pen_is_a_mouse_and_the_hand_that_holds_it_does_nothing() {
        let mut screen = Screen::new(Interaction::Text);
        // Above the screen it only points.
        assert_eq!(screen.pen(Moved, 5.0, Left), [at(5.0, 0.0)]);
        assert_eq!(
            screen.pen(Started, 6.0, Left),
            [at(6.0, 0.0), press(Left, true)]
        );
        assert!(screen.fingers.hold());
        assert_eq!(screen.finger(1, Started, 90.0, 90.0), []);
        assert_eq!(screen.pen(Moved, 7.0, Left), [at(7.0, 0.0)]);
        assert_eq!(screen.finger(1, Moved, 90.0, 190.0), []);
        assert_eq!(screen.finger(1, Ended, 90.0, 190.0), []);
        assert_eq!(
            screen.pen(Ended, 7.0, Left),
            [at(7.0, 0.0), press(Left, false)]
        );
        assert!(!screen.fingers.hold());
        assert_eq!(screen.pen(Cancelled, 7.0, Left), [CursorLeft]);
        // The button on its side is the right one, until it lifts.
        assert_eq!(screen.pen(Started, 6.0, Right)[1], press(Right, true));
        assert_eq!(screen.pen(Ended, 6.0, Left)[1], press(Right, false));
    }

    #[test]
    fn a_pen_ends_what_a_finger_does() {
        let mut screen = Screen::new(Interaction::Crosshair);
        let _ = screen.finger(1, Started, 10.0, 20.0);
        let _ = screen.finger(1, Moved, 30.0, 20.0);
        assert_eq!(
            screen.pen(Started, 6.0, Left),
            [
                press(Left, false),
                CursorLeft,
                at(6.0, 0.0),
                press(Left, true)
            ]
        );
        assert_eq!(screen.finger(1, Moved, 40.0, 20.0), []);
    }
}
