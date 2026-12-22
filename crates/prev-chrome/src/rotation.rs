//! Drawing only. Edits, layout and exports already use the final orientation.
use crate::ui::motion::Glide;
use iced::{Rectangle, Size, Vector};
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// Bounds before rotating about the centre, in the destination's axes.
    pub rect: Rectangle,
    pub angle: f32,
}

impl Pose {
    pub fn settled(rect: Rectangle) -> Self {
        Self { rect, angle: 0. }
    }

    /// Express the last painted frame relative to a newly committed turn.
    /// Keep any unfinished angle, even when reversing direction.
    pub fn retarget(mut self, quarters: i32) -> Self {
        if quarters % 2 != 0 {
            let size = Size::new(self.rect.height, self.rect.width);
            self.rect = Rectangle::new(
                self.rect.center() - Vector::new(size.width, size.height) * 0.5,
                size,
            );
        }
        self.angle -= quarters as f32 * FRAC_PI_2;
        self
    }

    pub fn toward(self, target: Rectangle, t: f32) -> Self {
        if t >= 1. {
            return Self::settled(target);
        }
        let rect = Rectangle::new(
            self.rect.position() + (target.position() - self.rect.position()) * t,
            Size::new(
                self.rect.width + (target.width - self.rect.width) * t,
                self.rect.height + (target.height - self.rect.height) * t,
            ),
        );
        Self {
            rect,
            angle: self.angle * (1. - t),
        }
    }
}

/// Use the same frame clock, ease-out and Reduce Motion setting as page glides.
pub fn progress() -> Glide {
    let mut glide = Glide::new(0.);
    glide.go_to(1., 0.17);
    glide
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::motion;
    use std::time::{Duration, Instant};

    #[test]
    fn rotation_chains_from_the_visible_angle_and_fit_and_then_stops() {
        let landscape = Rectangle::with_size(Size::new(300., 200.));
        let portrait = Rectangle::with_size(Size::new(100., 150.));
        let start = Pose::settled(landscape).retarget(1);
        assert_eq!(start.rect.center(), landscape.center());
        assert_eq!(start.rect.size(), Size::new(200., 300.));
        assert_eq!(start.angle, -FRAC_PI_2);
        let now = Instant::now();
        let mut glide = progress();
        assert!(glide.advance(now));
        assert!(glide.advance(now + Duration::from_millis(77)));
        let mid = start.toward(portrait, glide.value());
        assert!((-0.21..-0.18).contains(&mid.angle));
        assert!((111.0..114.0).contains(&mid.rect.width));
        for direction in [-1, 1] {
            let next = mid.retarget(direction);
            assert!((next.angle + direction as f32 * FRAC_PI_2 - mid.angle).abs() < 0.00001);
            assert_eq!(next.rect.center(), mid.rect.center());
            assert_eq!(next.rect.width, mid.rect.height);
        }
        for ms in [180, 188] {
            assert!(!glide.advance(now + Duration::from_millis(ms)));
            let end = start.toward(portrait, glide.value());
            assert_eq!(end.rect, portrait);
            assert_eq!(end.angle, 0.);
        }
    }

    #[test]
    fn rotation_skips_every_frame_with_reduce_motion() {
        motion::set_reduced(true);
        let mut glide = progress();
        assert!(!glide.advance(Instant::now()));
        assert_eq!(glide.value(), 1.);
        motion::set_reduced(false);
    }
}
