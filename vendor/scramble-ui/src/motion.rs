//! M3 Expressive spring motion.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// Stiffness and damping ratio of a spring, from the M3 motion tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub stiffness: f32,
    pub damping: f32,
}

impl Motion {
    /// The corners of a pressed button. No bounce.
    pub const FAST_SPATIAL: Motion = Motion {
        stiffness: 800.0,
        damping: 1.0,
    };
    /// Overshoots a little. Bars and drop cards coming in.
    pub const DEFAULT_SPATIAL: Motion = Motion {
        stiffness: 380.0,
        damping: 0.8,
    };
    /// Effects springs never overshoot; use them for color and opacity.
    pub const FAST_EFFECTS: Motion = Motion {
        stiffness: 3800.0,
        damping: 1.0,
    };
}

thread_local! {
    // The interface lives on one thread; tests run several of them at once.
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// Makes every spring jump straight to its target, and documents stop
/// stretching at their ends.
pub fn set_reduced(reduced: bool) {
    REDUCED.set(reduced);
    iced::widget::scrollable::set_stretch_allowed(!reduced);
}

pub fn reduced() -> bool {
    REDUCED.get()
}

/// Physical pixels to a logical one, as last heard: 1.0 until a window
/// reports another.
static SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Notes how many physical pixels a logical one spans, so moving
/// elements step by whole physical pixels. Elements that move learn it
/// from a window's Rescaled event; an app knowing it sooner can say.
pub fn set_scale_factor(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        SCALE.store(scale.to_bits(), Ordering::Relaxed);
    }
}

/// `offset`, in logical pixels, moved to the nearest whole physical
/// pixel. Text is drawn on whole pixels, its rows cut down to the pixel
/// above, while shapes are drawn between them; an element moved by a
/// fraction would have its text hop a pixel against its shapes, most
/// visibly as a spring settles.
pub fn snap(offset: f32) -> f32 {
    snap_at(offset, f32::from_bits(SCALE.load(Ordering::Relaxed)))
}

fn snap_at(offset: f32, scale: f32) -> f32 {
    (offset * scale).round() / scale
}

/// Largest integration step, for stability with stiff springs.
const STEP: f32 = 1.0 / 480.0;
/// Frames longer than this (a stall or a hidden window) are cut short.
const LONGEST_FRAME: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    motion: Motion,
    /// How close counts as arrived, in the value's units.
    precision: f32,
    last: Option<Instant>,
}

impl Spring {
    pub fn new(value: f32, motion: Motion) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            motion,
            precision: 0.01,
            last: None,
        }
    }

    pub fn precision(mut self, precision: f32) -> Self {
        self.precision = precision;
        self
    }

    pub fn go_to(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            if reduced() {
                self.jump_to(target);
            }
        }
    }

    pub fn jump_to(&mut self, target: f32) {
        self.target = target;
        self.value = target;
        self.velocity = 0.0;
        self.last = None;
    }

    /// Whether it could swing no further than a hair from its target, from
    /// where it is and how fast it goes.
    pub fn is_settled(&self) -> bool {
        let swing = self.velocity / self.motion.stiffness.sqrt();
        (self.value - self.target).hypot(swing) < self.precision
    }

    /// Advances to `now`. Returns whether the spring still moves.
    pub fn advance(&mut self, now: Instant) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            self.last = None;
            return false;
        }
        let Some(last) = self.last.replace(now) else {
            // The first frame only starts the clock.
            return true;
        };
        let mut remaining = now
            .saturating_duration_since(last)
            .as_secs_f32()
            .min(LONGEST_FRAME);
        let stiffness = self.motion.stiffness;
        let friction = 2.0 * self.motion.damping * stiffness.sqrt();
        while remaining > 0.0 {
            let step = remaining.min(STEP);
            let acceleration = -stiffness * (self.value - self.target) - friction * self.velocity;
            self.velocity += acceleration * step;
            self.value += self.velocity * step;
            remaining -= step;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            self.last = None;
            return false;
        }
        true
    }
}

/// A short timed move from one value to another, easing out: quick to
/// answer, soft to land, never past its end. Springs are for things that
/// bounce; this is for panels, menus and pages, which must be in place by a
/// known moment.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Glide {
    from: f32,
    target: f32,
    seconds: f32,
    value: f32,
    start: Option<Instant>,
    moving: bool,
}

/// One frame at 120 Hz. The frame that starts a move already shows this
/// much of it, so an answer is on screen at once.
pub const FIRST_FRAME: f32 = 1.0 / 120.0;

impl Glide {
    /// Panels, and the page that moves with them.
    pub const PANEL: f32 = 0.2;
    /// Menus, popovers and dialogs coming in.
    pub const APPEAR: f32 = 0.14;
    /// Menus, popovers and dialogs going away.
    pub const VANISH: f32 = 0.1;
    /// Button shading, and the pill of a switch.
    pub const SHADE: f32 = 0.12;
    /// Jumps between pages, zoom steps and page turns.
    pub const PAGE: f32 = 0.2;

    pub fn new(value: f32) -> Self {
        Self {
            from: value,
            target: value,
            seconds: 0.0,
            value,
            start: None,
            moving: false,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Moves to `target` from wherever it is now, in `seconds`.
    pub fn go_to(&mut self, target: f32, seconds: f32) {
        if target == self.target {
            return;
        }
        self.from = self.value;
        self.target = target;
        self.seconds = seconds;
        self.start = None;
        self.moving = true;
        if reduced() {
            self.jump_to(target);
        }
    }

    pub fn jump_to(&mut self, target: f32) {
        *self = Self::new(target);
    }

    /// Advances to `now`. Returns whether it still moves.
    pub fn advance(&mut self, now: Instant) -> bool {
        if !self.moving {
            return false;
        }
        if reduced() {
            self.jump_to(self.target);
            return false;
        }
        let start = *self.start.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f32() + FIRST_FRAME;
        let t = (elapsed / self.seconds.max(FIRST_FRAME)).min(1.0);
        if t >= 1.0 {
            self.jump_to(self.target);
            return false;
        }
        self.value = self.from + (self.target - self.from) * ease_out(t);
        true
    }
}

/// Most of the way early, and no speed left at the end.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// How far a move of `seconds` begun at `since` is by `now`, eased out:
/// from 0 to 1.
pub fn eased(since: Instant, now: Instant, seconds: f32) -> f32 {
    ease_out(now.saturating_duration_since(since).as_secs_f32() / seconds.max(f32::EPSILON))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(spring: &mut Spring, seconds: f32) -> f32 {
        let start = Instant::now();
        let mut peak = spring.value;
        let mut frame = 0;
        spring.advance(start);
        while frame < (seconds * 120.0) as u32 {
            frame += 1;
            let now = start + Duration::from_secs_f32(frame as f32 / 120.0);
            spring.advance(now);
            peak = peak.max(spring.value);
        }
        peak
    }

    #[test]
    fn offsets_snap_to_whole_physical_pixels() {
        assert_eq!(snap_at(0.3, 1.0), 0.0);
        assert_eq!(snap_at(0.3, 2.0), 0.5);
        assert_eq!(snap_at(-0.3, 1.0), 0.0);
        assert_eq!(snap_at(-0.7, 1.0), -1.0);
        assert_eq!(snap_at(12.6, 1.0), 13.0);
    }

    #[test]
    fn spatial_springs_overshoot_and_settle() {
        let mut spring = Spring::new(0.0, Motion::DEFAULT_SPATIAL);
        spring.go_to(1.0);
        let peak = run(&mut spring, 1.0);
        assert!(peak > 1.01, "expressive springs bounce, peak {peak}");
        assert!(spring.is_settled());
        assert_eq!(spring.value, 1.0);
    }

    #[test]
    fn effects_and_button_springs_do_not_overshoot() {
        for motion in [Motion::FAST_EFFECTS, Motion::FAST_SPATIAL] {
            let mut spring = Spring::new(0.0, motion).precision(0.001);
            spring.go_to(1.0);
            let peak = run(&mut spring, 1.0);
            assert!(peak <= 1.0 + 1e-3, "peak {peak}");
            assert!(spring.is_settled());
        }
    }

    #[test]
    fn settled_springs_stop_asking_for_frames() {
        let mut spring = Spring::new(4.0, Motion::DEFAULT_SPATIAL);
        assert!(!spring.advance(Instant::now()));
        spring.jump_to(2.0);
        assert!(!spring.advance(Instant::now()));
        assert_eq!(spring.value, 2.0);
    }

    /// Every length Cove uses is over in well under a quarter of a second,
    /// shows something on its first frame and never goes past its end.
    #[test]
    fn glides_answer_at_once_and_land_without_a_bounce() {
        for seconds in [
            Glide::PANEL,
            Glide::APPEAR,
            Glide::VANISH,
            Glide::SHADE,
            Glide::PAGE,
        ] {
            set_reduced(false);
            let mut glide = Glide::new(0.0);
            glide.go_to(1.0, seconds);
            let start = Instant::now();
            let (mut frames, mut last) = (0, 0.0);
            while glide.advance(start + Duration::from_secs_f32(frames as f32 / 120.0)) {
                assert!(glide.value() > last && glide.value() < 1.0);
                last = glide.value();
                frames += 1;
            }
            assert_eq!(glide.value(), 1.0);
            assert!(frames > 8, "{seconds}: {frames} frames is a cut");
            assert!((frames as f32) / 120.0 < 0.25, "{seconds}: {frames} frames");
        }
    }

    #[test]
    fn a_glide_turned_back_goes_from_where_it_is() {
        let mut glide = Glide::new(0.0);
        glide.go_to(1.0, 0.2);
        let start = Instant::now();
        glide.advance(start);
        glide.advance(start + Duration::from_millis(50));
        let there = glide.value();
        assert!(there > 0.3 && there < 1.0);
        glide.go_to(0.0, 0.2);
        assert_eq!(glide.value(), there);
        glide.advance(start + Duration::from_millis(58));
        assert!(glide.value() < there && glide.value() > 0.5 * there);
    }
}
