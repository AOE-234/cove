//! Pointer positions stay in window points, independent of content translation.
use super::{Duration, Instant, Point, Vector};

#[derive(Default, Debug, Clone, Copy)]
pub(super) enum Hand {
    #[default]
    Idle,
    Held {
        last: Point,
        at: Instant,
        velocity: Vector,
    },
    Gliding {
        at: Instant,
        velocity: Vector,
    },
}

impl Hand {
    pub fn active(self) -> bool {
        !matches!(self, Self::Idle)
    }
    pub fn dragging(self) -> bool {
        matches!(self, Self::Held { .. })
    }

    pub fn press(last: Point, at: Instant) -> Self {
        Self::Held {
            last,
            at,
            velocity: Vector::ZERO,
        }
    }

    pub fn drag(&mut self, position: Point, now: Instant) -> Vector {
        let Self::Held { last, at, velocity } = self else {
            return Vector::ZERO;
        };
        let delta = *last - position;
        if delta != Vector::ZERO {
            let dt = now.saturating_duration_since(*at).as_secs_f32();
            // Filter velocity only. Never smooth or defer the actual pointer travel.
            let weight = (-dt / 0.023).exp();
            *velocity = *velocity * weight + delta * ((1. - weight) / dt.max(0.001));
            *last = position;
            *at = now;
        }
        delta
    }

    pub fn release(&mut self, now: Instant) -> bool {
        if let Self::Held { at, velocity, .. } = *self
            && now.saturating_duration_since(at) < Duration::from_millis(35)
            && velocity.x.hypot(velocity.y) > 80.
        {
            *self = Self::Gliding { at: now, velocity };
            true
        } else {
            *self = Self::Idle;
            false
        }
    }

    pub fn stop_glide(&mut self) {
        if matches!(self, Self::Gliding { .. }) {
            *self = Self::Idle;
        }
    }

    pub fn advance(&mut self, now: Instant) -> Option<Vector> {
        let Self::Gliding { at, velocity } = self else {
            return None;
        };
        // A page that was slow to draw shortens the glide, it does not end it.
        let dt = now.saturating_duration_since(*at).as_secs_f32().min(0.1);
        // Slower than this the page would creep on by single pixels.
        if velocity.x.hypot(velocity.y) < 30. {
            *self = Self::Idle;
            return None;
        }
        // A layout pass may replay redraw before the next display tick.
        if dt < 1. / 240. {
            return Some(Vector::ZERO);
        }
        // Integrate exponential friction over the frame, including at variable refresh.
        let decay = (-dt / 0.28).exp();
        let delta = *velocity * (0.28 * (1. - decay));
        *velocity = *velocity * decay;
        *at = now;
        Some(delta)
    }
}
