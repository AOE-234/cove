//! Stretching past the top or bottom of a document under the fingers, and
//! springing back, as Mac scroll views do. The stretch only moves the
//! picture: the scroll offset stays inside the content.

use crate::core::time::Instant;

use std::cell::Cell;

/// Where a scroll comes from. Only fingers and their glide stretch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Touch {
    /// A mouse wheel, or a scroll without a gesture.
    #[default]
    Wheel,
    /// Fingers on a trackpad or Magic Mouse.
    Fingers,
    /// The glide after the fingers lift.
    Coasting,
    /// The last event of a gesture or of its glide.
    Lifted,
}

fn wheel() -> Touch {
    Touch::Wheel
}

thread_local! {
    // The interface lives on one thread; tests run several of them at once.
    static SOURCE: Cell<fn() -> Touch> = const { Cell::new(wheel) };
    static BUTTONS: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static ALLOWED: Cell<bool> = const { Cell::new(true) };
}

/// Tells scrollables where the scroll being handled comes from. Until an
/// app says, every scroll counts as a wheel and nothing stretches.
pub fn set_touch_source(source: fn() -> Touch) {
    SOURCE.set(source);
}

/// Tells scrollables whether any mouse button is currently held down, so a
/// held stretch releases even when an overlay captures the release event.
pub fn set_button_source(source: fn() -> bool) {
    BUTTONS.set(Some(source));
}

/// Turns stretching and gliding switches off, for Reduced Motion.
pub fn set_stretch_allowed(allowed: bool) {
    ALLOWED.set(allowed);
}

/// Whether Reduced Motion is off.
pub(crate) fn motion_allowed() -> bool {
    ALLOWED.get()
}

pub(super) fn button_down() -> Option<bool> {
    BUTTONS.get().map(|source| source())
}

pub(super) fn touch() -> Touch {
    if ALLOWED.get() {
        SOURCE.get()()
    } else {
        Touch::Wheel
    }
}

/// How much of a pull past an end shows, as on the Mac.
const RESISTANCE: f32 = 0.55;
/// Rate of the critically damped spring back, per second: about 0.4 s
/// from a full stretch to rest.
const RATE: f32 = 14.0;
/// A glide event's share of a second, to turn its distance into a speed.
const GLIDE_FRAME: f32 = 1.0 / 120.0;
/// Speed cap for a glide meeting an end, in points per second.
const FASTEST_BOUNCE: f32 = 2500.0;

fn rubber(pull: f32, extent: f32) -> f32 {
    let extent = extent.max(1.0);
    pull.signum() * (1.0 - 1.0 / (pull.abs() * RESISTANCE / extent + 1.0)) * extent
}

fn unrubber(shown: f32, extent: f32) -> f32 {
    let extent = extent.max(1.0);
    let shown_abs = shown.abs().min(extent - 1.0);
    shown.signum() * extent / RESISTANCE * shown_abs / (extent - shown_abs)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Back {
    from: f32,
    velocity: f32,
    start: Option<Instant>,
    shown: f32,
}

/// The stretch at one end of a scrollable's vertical axis, in offset
/// units: above zero past the end, below zero before the start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Stretch {
    /// Distance the fingers pulled past the end.
    pull: f32,
    /// The spring back after a lift, or a glide's bounce.
    back: Option<Back>,
    /// This glide already bounced.
    bounced: bool,
}

impl Stretch {
    /// The distance to move the picture, in whole points.
    pub(super) fn shown(&self, extent: f32) -> f32 {
        self.back
            .map_or_else(|| rubber(self.pull, extent), |back| back.shown)
            .round()
    }

    pub(super) fn is_active(&self) -> bool {
        self.pull != 0.0 || self.back.is_some()
    }

    pub(super) fn holding(&self) -> bool {
        self.pull != 0.0 && self.back.is_none()
    }

    /// Takes the part of a finger movement that undoes the stretch, and
    /// returns what is left to scroll.
    pub(super) fn grab(&mut self, movement: f32, extent: f32) -> f32 {
        self.bounced = false;
        if let Some(back) = self.back.take() {
            self.pull = unrubber(back.shown, extent);
        }
        if self.pull * movement >= 0.0 {
            return movement;
        }
        let pull = self.pull + movement;
        if pull * self.pull <= 0.0 {
            self.pull = 0.0;
            pull
        } else {
            self.pull = pull;
            0.0
        }
    }

    /// Adds finger movement the content could not scroll.
    pub(super) fn pull(&mut self, leftover: f32) {
        self.pull += leftover;
    }

    /// A glide met an end with `leftover` still to go.
    pub(super) fn bounce(&mut self, leftover: f32, extent: f32) {
        if self.bounced || leftover == 0.0 {
            return;
        }
        self.bounced = true;
        let from = self.shown(extent);
        self.pull = 0.0;
        self.back = Some(Back {
            from,
            velocity: (leftover / GLIDE_FRAME).clamp(-FASTEST_BOUNCE, FASTEST_BOUNCE),
            start: None,
            shown: from,
        });
    }

    /// The fingers let go: spring back from where the stretch is.
    pub(super) fn release(&mut self, extent: f32) {
        if self.holding() {
            let from = rubber(self.pull, extent);
            self.pull = 0.0;
            self.back = Some(Back {
                from,
                velocity: 0.0,
                start: None,
                shown: from,
            });
        }
    }

    /// After a hold, springs back from where the picture stopped, so the
    /// time held does not make it jump.
    pub(super) fn resume(&mut self) {
        if let Some(back) = &mut self.back {
            *back = Back {
                from: back.shown,
                velocity: 0.0,
                start: None,
                shown: back.shown,
            };
        }
    }

    /// Advances the spring to `now`. Returns whether the picture still
    /// moves or is held.
    pub(super) fn advance(&mut self, now: Instant) -> bool {
        let Some(back) = &mut self.back else {
            return self.pull != 0.0;
        };
        let start = *back.start.get_or_insert(now);
        let t = now.saturating_duration_since(start).as_secs_f32();
        let x = (back.from + (back.velocity + RATE * back.from) * t) * (-RATE * t).exp();
        back.shown = x;
        if t >= 2.0 / RATE && x.abs() < 0.25 {
            self.back = None;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::time::Duration;

    const EXTENT: f32 = 800.0;

    fn frames(stretch: &mut Stretch, start: Instant, count: u32) -> Vec<f32> {
        (0..count)
            .map(|frame| {
                let _ = stretch.advance(start + Duration::from_secs_f32(frame as f32 / 120.0));
                stretch.shown(EXTENT)
            })
            .collect()
    }

    #[test]
    fn a_pull_shows_less_than_the_fingers_moved_and_round_trips() {
        assert_eq!(rubber(0.0, EXTENT), 0.0);
        for pull in [9.0, 40.0, 200.0, -120.0] {
            let shown = rubber(pull, EXTENT);
            assert!(shown.abs() < pull.abs() * RESISTANCE + 0.01, "{pull}: {shown}");
            assert!(shown.abs() > pull.abs() * 0.4, "{pull}: {shown}");
            assert!((unrubber(shown, EXTENT) - pull).abs() < 0.01);
        }
        assert!(rubber(1.0e6, EXTENT) < EXTENT);
    }

    #[test]
    fn moving_back_undoes_the_stretch_before_scrolling() {
        let mut stretch = Stretch::default();
        stretch.pull(-30.0);
        assert_eq!(stretch.grab(10.0, EXTENT), 0.0);
        assert_eq!(stretch.grab(-5.0, EXTENT), -5.0);
        assert_eq!(stretch.grab(30.0, EXTENT), 10.0);
        assert!(!stretch.is_active());
    }

    #[test]
    fn a_release_springs_back_without_overshoot() {
        let mut stretch = Stretch::default();
        stretch.pull(-90.0);
        let held = stretch.shown(EXTENT);
        stretch.release(EXTENT);
        let shown = frames(&mut stretch, Instant::now(), 90);
        assert_eq!(shown[0], held);
        assert!(shown.windows(2).all(|w| w[1] >= w[0] && w[1] <= 0.0), "{shown:?}");
        let rest = shown.iter().position(|s| *s == 0.0).unwrap();
        assert!((20..=60).contains(&rest), "back at rest after {rest} frames");
        assert!(!stretch.is_active());
    }

    #[test]
    fn a_glide_bounces_once_and_comes_back() {
        let mut stretch = Stretch::default();
        stretch.bounce(18.0, EXTENT);
        stretch.bounce(17.0, EXTENT);
        let shown = frames(&mut stretch, Instant::now(), 120);
        let peak = shown.iter().copied().fold(0.0, f32::max);
        assert!((20.0..=80.0).contains(&peak), "peak {peak}");
        assert!(shown.iter().all(|s| *s >= 0.0));
        assert!(!stretch.is_active(), "{shown:?}");
    }
}
