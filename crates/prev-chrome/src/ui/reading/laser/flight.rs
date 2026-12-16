//! Only the Laser's drawn dot leaves the pointer. All distances here are
//! local to the document. Nothing outside the view is polled or moved.
use super::{Duration, Instant, Point, Size, Vector};

#[derive(Debug, Clone, Copy)]
enum Phase {
    Bounce {
        speed: Vector,
        restitution: f32,
    },
    Roll {
        speed_x: f32,
        since: Instant,
    },
    Rest,
    Return {
        from: Point,
        since: Instant,
        seconds: f32,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    pub point: Point,
    pub squash: f32,
    at: Instant,
    phase: Phase,
}

impl Flight {
    pub fn launch(point: Point, last_motion: Vector, size: Size, now: Instant) -> Self {
        // Reflect only the outward component at the nearest edge. A quick
        // sideways flick adds lift, but a slow exit carries no minimum kick.
        let left = point.x;
        let right = size.width - point.x;
        let floor = size.height - point.y;
        let mut speed = Vector::new(
            last_motion.x.clamp(-1800., 1800.),
            last_motion.y.clamp(-1600., 1600.),
        );
        if floor <= point.y.min(left).min(right) {
            speed.y = -speed.y.abs() * 0.48;
        } else if point.y <= left.min(right) {
            speed.y = speed.y.abs() * 0.8;
        } else {
            speed.x = if left < right {
                speed.x.abs()
            } else {
                -speed.x.abs()
            };
            speed.y = (speed.y - (speed.x.abs() - 320.).max(0.) * 0.65).max(-1600.);
        }
        Self {
            point,
            squash: 0.,
            at: now,
            phase: Phase::Bounce {
                speed,
                restitution: 0.79,
            },
        }
    }

    pub fn moving(&self) -> bool {
        !matches!(self.phase, Phase::Rest)
    }

    pub fn returning(&self) -> bool {
        matches!(self.phase, Phase::Return { .. })
    }

    pub fn attract(&mut self, target: Point, now: Instant) {
        // New mouse moves update the endpoint, never restart the clock.
        if !self.returning() {
            let seconds = (0.072 + self.point.distance(target) * 0.00013).min(0.21);
            self.phase = Phase::Return {
                from: self.point,
                since: now.max(self.at),
                seconds,
            };
        }
    }

    /// True when the real pointer takes over again. A resting dot needs no
    /// further frames. Advance by elapsed time, including late frames.
    pub fn advance(
        &mut self,
        now: Instant,
        size: Size,
        radius: f32,
        target: Option<Point>,
    ) -> bool {
        let dt = now.saturating_duration_since(self.at).as_secs_f32();
        self.at = now.max(self.at);
        // Exponential recovery, including during a return or the last roll.
        self.squash *= (-dt / 0.021).exp();
        if self.squash < 0.005 {
            self.squash = 0.;
        }
        if let Phase::Return {
            from,
            since,
            seconds,
        } = self.phase
        {
            let Some(target) = target else { return true };
            let t = (self.at.saturating_duration_since(since).as_secs_f32() / seconds).min(1.);
            // Smooth acceleration and a soft landing at the moving target.
            self.point = from + (target - from) * (t * t * (3. - 2. * t));
            return t >= 1.;
        }

        let inset = (radius + 5.).min(0.5 * size.width.min(size.height));
        let right = size.width - inset;
        let bottom = size.height - inset;
        self.point.x = self.point.x.clamp(inset, right);
        self.point.y = self.point.y.clamp(inset, bottom);
        if dt > 0.75 || matches!(self.phase, Phase::Rest) {
            self.point.y = bottom;
            self.phase = Phase::Rest;
            return false;
        }
        let g = gravity(size);
        // Integrate in short steps even on slow displays. Preserve overshoot
        // at each reflection, including a wall hit during a roll.
        let steps = (dt * 240.).ceil() as u32;
        let h = dt / steps.max(1) as f32;
        for _ in 0..steps {
            let vx = match &mut self.phase {
                Phase::Bounce { speed, .. } => &mut speed.x,
                Phase::Roll { speed_x, .. } => speed_x,
                _ => break,
            };
            self.point.x += *vx * h;
            if self.point.x < inset || self.point.x > right {
                let edge = self.point.x.clamp(inset, right);
                self.point.x = (edge + (edge - self.point.x) * 0.91).clamp(inset, right);
                *vx *= -0.91;
            }
            if let Phase::Roll { speed_x, since } = &mut self.phase {
                self.point.y = bottom;
                *speed_x *= (-4.2 * h).exp();
                if speed_x.abs() < 1.
                    && self.squash == 0.
                    && self.at.saturating_duration_since(*since) >= Duration::from_millis(80)
                {
                    self.phase = Phase::Rest;
                }
                continue;
            }
            let Phase::Bounce { speed, restitution } = &mut self.phase else {
                break;
            };
            self.point.y += (speed.y + 0.5 * g * h) * h;
            speed.y += g * h;
            if self.point.y < inset {
                self.point.y = (2. * inset - self.point.y).min(bottom);
                speed.y = speed.y.abs() * 0.8;
            }
            if self.point.y >= bottom && speed.y > 0. {
                self.squash = self.squash.max((speed.y / 1300.).min(1.));
                speed.y *= -*restitution;
                if speed.y * speed.y < 2. * g * 1.5 {
                    self.point.y = bottom;
                    self.phase = Phase::Roll {
                        speed_x: speed.x,
                        since: self.at,
                    };
                } else {
                    self.point.y = (bottom - (self.point.y - bottom) * *restitution).max(inset);
                    *restitution = (*restitution - 0.065).max(0.4);
                    speed.x *= 0.89;
                }
            }
        }
        false
    }
}

fn gravity(size: Size) -> f32 {
    (size.height * 3.75).clamp(1100., 4600.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gentle_floor_exit_has_no_kick_and_a_fast_roll_coasts_through_wall_contact() {
        let t = Instant::now();
        let size = Size::new(980., 650.);
        let mut slow = Flight::launch(Point::new(300., 648.), Vector::new(-12., 30.), size, t);
        let mut fast = Flight::launch(Point::new(965., 649.), Vector::new(920., 30.), size, t);
        let mut previous = 921.;
        let mut reflected = false;
        for i in 1..=240 {
            let at = t + Duration::from_secs_f32(i as f32 / 120.);
            for dot in [&mut slow, &mut fast] {
                dot.advance(at, size, 6., None);
                assert!(dot.point.y >= 638.);
            }
            if let Phase::Roll { speed_x, .. } = fast.phase {
                reflected |= speed_x < 0.;
                assert!(speed_x.abs() < previous);
                previous = speed_x.abs();
            } else if i > 6 {
                assert!(previous < 1.1);
            }
        }
        assert!(reflected && !fast.moving() && !slow.moving());
        assert!((296.0..300.0).contains(&slow.point.x));
    }

    #[test]
    fn a_fast_side_flick_lifts_bounces_rolls_and_eases_flat_before_sleep() {
        let t = Instant::now();
        let size = Size::new(900., 600.);
        let mut flight = Flight::launch(Point::new(898., 500.), Vector::new(1480., -90.), size, t);
        let mut peak = 500_f32;
        let mut rolls = 0;
        let mut impacts = 0;
        for frame in 1..=720 {
            let at = t + Duration::from_secs_f32(frame as f32 / 120.);
            let before = flight.squash;
            flight.advance(at, size, 6., None);
            peak = peak.min(flight.point.y);
            if flight.squash > before {
                impacts += 1;
            }
            if let Phase::Roll { speed_x, .. } = flight.phase {
                if rolls == 0 {
                    assert!(speed_x.abs() > 100. && flight.squash > 0.);
                } else if rolls == 1 {
                    assert!(flight.squash > 0. && flight.squash < before);
                }
                rolls += 1;
            }
        }
        assert!(peak < 430. && impacts >= 3 && rolls > 40);
        assert!(!flight.moving());
        assert_eq!((flight.point.y, flight.squash), (589., 0.));
    }

    #[test]
    fn disabling_gravity_or_system_motion_cancels_and_prevents_flight() {
        let mut overlay = super::super::LaserOverlayState::default();
        let mut laser = super::super::LaserState::default();
        let size = Size::new(600., 400.);
        let t = Instant::now();
        for (gravity, motion) in [(false, true), (true, false)] {
            overlay.cursor = Some(Point::new(12., 100.));
            overlay.leave_window(t, size, true);
            assert!(overlay.flight.is_some());
            laser.apply(super::super::Event::SetGravity(gravity));
            super::super::set_system_motion(motion);
            overlay.sync_motion(laser.gravity);
            assert!(overlay.flight.is_none());
            overlay.cursor = Some(Point::new(12., 100.));
            overlay.leave_window(t, size, laser.gravity);
            assert!(overlay.dot().is_none());
            super::super::set_system_motion(true);
        }
    }

    #[test]
    fn the_first_arc_has_the_same_weight_on_different_displays() {
        let t = Instant::now();
        let size = Size::new(980., 650.);
        let toss = Flight::launch(Point::new(780., 370.), Vector::new(-1320., 840.), size, t);
        let track = |hz: u32| {
            let mut dot = toss;
            let mut positions = vec![];
            let mut impacts = 0;
            let mut side = false;
            let mut previous_x = dot.point.x;
            for frame in 1..=7 * hz {
                let at = t + Duration::from_secs_f64(f64::from(frame) / f64::from(hz));
                let prior = dot.squash;
                assert!(!dot.advance(at, size, 6., None));
                assert!(
                    (11.0..=969.).contains(&dot.point.x) && (11.0..=639.).contains(&dot.point.y)
                );
                if dot.squash > prior {
                    impacts += 1;
                }
                side |= dot.point.x > previous_x;
                previous_x = dot.point.x;
                if frame % (hz / 10) == 0 {
                    positions.push(dot.point);
                }
            }
            assert!(
                side && impacts >= 4,
                "needed multiple floor and side rebounds: {impacts}"
            );
            assert!(!dot.moving() && dot.squash == 0.);
            assert_eq!(dot.point.y, 639.);
            assert_eq!(positions[61], positions[69]);
            positions
        };
        let reference = track(120);
        for hz in [30, 60, 90] {
            let other = track(hz);
            for (i, (a, b)) in reference.iter().zip(&other).take(20).enumerate() {
                assert!(a.distance(*b) < 6., "at {hz} Hz step {i}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn the_magnet_tracks_a_moving_target_and_never_restarts_its_clock() {
        let t = Instant::now();
        let size = Size::new(1200., 700.);
        let mut dot = Flight::launch(Point::new(100., 210.), Vector::default(), size, t);
        let mut returned = None;
        for i in 0..=28 {
            let at = t + Duration::from_millis(i * 8);
            let target = Point::new(1050. - i as f32 * 9., 390.);
            dot.attract(target, at);
            let done = dot.advance(at, size, 6., Some(target));
            assert!((99.9..=target.x + 0.01).contains(&dot.point.x));
            if i == 0 {
                assert_eq!(dot.point, Point::new(100., 210.));
            }
            if done {
                assert!(dot.point.distance(target) < 0.01);
                returned = Some(i);
                break;
            }
        }
        assert!(matches!(returned, Some(10..=27)));
    }

    #[test]
    fn late_frames_shrinking_panes_and_an_interrupted_throw_stay_bounded() {
        let t = Instant::now();
        let size = Size::new(900., 550.);
        let mut dot = Flight::launch(
            Point::new(850., 530.),
            Vector::new(-20_000., 20_000.),
            size,
            t,
        );
        dot.advance(t + Duration::from_millis(130), Size::new(6., 4.), 11., None);
        assert!((0.0..=6.).contains(&dot.point.x) && (0.0..=4.).contains(&dot.point.y));
        dot.advance(t + Duration::from_secs(30), size, 11., None);
        assert!(!dot.moving());
        let back = t + Duration::from_secs(31);
        dot.attract(Point::new(20., 140.), back);
        assert!(dot.moving());
        let mut overlay = super::super::LaserOverlayState {
            flight: Some(dot),
            dragging: true,
            ..Default::default()
        };
        overlay.sync(0, true, true);
        assert!(
            overlay.dot().is_none() && !overlay.dragging,
            "an open menu suspends the dot"
        );
        overlay.flight = Some(dot);
        overlay.sync(1, true, false);
        assert!(
            overlay.dot().is_none(),
            "a previous tab's motion must not resume"
        );
    }
}
